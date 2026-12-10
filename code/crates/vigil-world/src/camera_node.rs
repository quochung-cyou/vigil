//! The room node's ceiling IR camera inside the simulated world: what the
//! camera driver would hand to perception, rendered with the radiometric
//! simulator (vigil-optics): LED and moonlight, the camera equation, shot
//! and read noise, auto-exposure, 10-bit ADC, then the camera's 8-bit
//! gamma-encoded output at 320 × 180 (the IMX708 frame downscaled).
//!
//! The same capture serves the in-loop room node (vigil-world) and the
//! training data (vigil-perception-lab), so the model trains on exactly the
//! images it later sees.

use std::borrow::Cow;
use vigil_contract::{Layout, RobotSpec, SensorSpec, WorldFrame};
use vigil_optics::SceneSource;
use vigil_optics::camera::{Fisheye, LensSpread, RelIllum, NATIVE_SIZE_PX};
use vigil_optics::geometry::V3;
use vigil_optics::outputs::tone_map;
use vigil_optics::render::{self, Image, Lights, Settings};
use vigil_optics::scene::Scene;
use vigil_optics::sensor::{self, Metering, SensorParams};
use vigil_optics::sources::{LedArray, Moon};
use vigil_perception::spec::{CAMERA_H, CAMERA_W};
use vigil_perception::Calibration;

/// Rays per pixel per axis (anti-aliasing of the 320 × 180 image) [D].
pub const SAMPLES_PER_AXIS: u32 = 3;

/// One frame from the camera.
pub struct Capture {
    /// CAMERA_W × CAMERA_H 8-bit IR values: what perception receives.
    pub pixels: Vec<u8>,
    /// The rendered frame (range, class per pixel): ground truth for labels only.
    pub image: Image,
}

/// Variations of a physical installation, for training data [D].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Variation {
    /// Mount position error, m.
    pub mount_offset: [f64; 3],
    /// Axis error, added to the unit axis before normalising.
    pub axis_offset: [f64; 3],
    /// LED intensity relative to nominal (ageing, temperature, unit spread).
    pub led_scale: f64,
    pub moon: bool,
}

impl Variation {
    /// The installation tolerance the sampler and the episodes draw [D]:
    /// each `mount_offset` component uniform in ±this, m, x, y, z. Drawn by
    /// `Variation::draw`, which vigil-perception-lab `sampler::draw_scene`
    /// and `episodes::finish` call, and the jitter box the lab's dining-set
    /// view test spans.
    pub const MOUNT_JITTER_M: [f64; 3] = [0.02, 0.02, 0.015];
    /// The same for each `axis_offset` component (x, y, z), added to the
    /// unit axis before normalising.
    pub const AXIS_JITTER: [f64; 3] = [0.02; 3];

    /// One installation's variation for training data, drawn from `rng` in
    /// this order: mount x, y, z (±`MOUNT_JITTER_M`), axis x, y, z
    /// (±`AXIS_JITTER`), the LED scale (0.8-1.2) [D], then the moon (on in
    /// 60 % of draws) [D]. The one draw the lab's sampler and episodes share.
    pub fn draw(rng: &mut impl rand::Rng) -> Variation {
        let (m, a) = (Variation::MOUNT_JITTER_M, Variation::AXIS_JITTER);
        Variation {
            mount_offset: [rng.gen_range(-m[0]..m[0]), rng.gen_range(-m[1]..m[1]), rng.gen_range(-m[2]..m[2])],
            axis_offset: [rng.gen_range(-a[0]..a[0]), rng.gen_range(-a[1]..a[1]), rng.gen_range(-a[2]..a[2])],
            led_scale: rng.gen_range(0.8..1.2),
            moon: rng.gen_bool(0.6),
        }
    }
}

impl Default for Variation {
    fn default() -> Self {
        Variation {
            mount_offset: [0.0; 3],
            axis_offset: [0.0; 3],
            led_scale: 1.0,
            moon: true,
        }
    }
}

/// How far the unit's lens sits under the ceiling, m: vigil-hw room.rs
/// INSTALL's camera_mount z (2.36) under its ceiling_z (2.40). RV-A's spread
/// keeps it at every height: "the unit's lens is at H − 0.04 m in the same
/// corner (today 2.36 under 2.40)".
pub const LENS_BELOW_CEILING_M: f64 = 0.04;

/// One unit installed by the real-video plan's spread (RV-A,
/// docs/results/perception_realvideo_preregistration.md) in place of
/// `Variation`'s mount and axis errors. The room is built to its ceiling
/// (`apartment::with_ceiling`), the lens `LENS_BELOW_CEILING_M` under it in
/// the nominal corner, the nominal axis turned, and the lens spread
/// (vigil-optics `LensSpread`). The LED and the moon stay `Variation`'s.
/// vigil-perception-lab's sampler draws it (`sampler::draw_spread`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spread {
    /// H: the ceiling the room is built to, m (a layout height, so f32).
    pub ceiling_m: f32,
    /// The nominal axis tipped towards image down (steeper) by this, degrees.
    pub pitch_deg: f64,
    /// Then turned about the vertical, counter-clockwise seen from above, degrees.
    pub yaw_deg: f64,
    /// Then the image rolled, image right turned towards image down, degrees.
    pub roll_deg: f64,
    /// w: the lens's weight on the brief-matched mapping (`LensSpread::kb_weight`).
    pub kb_weight: f64,
    /// The focal length's scale (`LensSpread::focal_scale`).
    pub focal_scale: f64,
}

impl Spread {
    /// The lens under this ceiling, in the corner of the nominal `mount`.
    pub fn lens_position(&self, mount: V3) -> V3 {
        V3::new(mount.x, mount.y, self.ceiling_m as f64 - LENS_BELOW_CEILING_M)
    }

    /// The unit `axis` tipped by the pitch about its horizontal image right
    /// (vigil-optics `CameraPose::looking`, no roll), then turned by the yaw
    /// about the vertical.
    pub fn turned_axis(&self, axis: V3) -> V3 {
        let p = vigil_optics::lens::CameraPose::looking(V3::ZERO, axis);
        let (s, c) = self.pitch_deg.to_radians().sin_cos();
        let a = p.axis * c + p.down * s;
        let (s, c) = self.yaw_deg.to_radians().sin_cos();
        V3::new(a.x * c - a.y * s, a.x * s + a.y * c, a.z)
    }

    /// The lens's mapping and roll.
    pub fn lens(&self) -> LensSpread {
        LensSpread { kb_weight: self.kb_weight, focal_scale: self.focal_scale, roll_rad: self.roll_deg.to_radians() }
    }
}

pub struct CeilingCamera {
    /// What its scenes are built from (vigil_optics::SceneSource).
    layout: Layout,
    /// A spread unit's ceiling (`Spread::ceiling_m`): every room it renders
    /// is built to it (`room`). None: rooms as given.
    ceiling_m: Option<f32>,
    robot: RobotSpec,
    fixed: Scene,
    cam: Fisheye,
    sensor: SensorParams,
    lights: Lights,
    settings: Settings,
    seed: u64,
    pub spec: SensorSpec,
}

/// The installation's calibration of a ceiling camera as the product knows
/// it (`CeilingCamera::calibration`): its spec's nominal mount and axis, at
/// the image size perception receives.
pub fn calibration_of(spec: &SensorSpec) -> Calibration {
    Calibration::from_sensor(spec, CAMERA_W as u32, CAMERA_H as u32)
}

impl CeilingCamera {
    /// The ceiling camera of an apartment; `sensors` must contain a CeilingCamera.
    pub fn new(layout: &Layout, robot: &RobotSpec, sensors: &[SensorSpec], seed: u64, var: Variation) -> Result<Self, String> {
        CeilingCamera::installed(layout, robot, sensors, seed, var, None)
    }

    /// `new`, or with `spread` a unit installed by RV-A's spread: its room
    /// `layout` built to the spread's ceiling (`apartment::with_ceiling`, an
    /// error if it cannot be), the lens there in the nominal corner, the
    /// spread's axis and lens, and `var`'s LED scale and moon (not its mount
    /// and axis errors). Its calibration stays the nominal one
    /// (`calibration`): the product does not know its unit's error.
    pub fn installed(layout: &Layout, robot: &RobotSpec, sensors: &[SensorSpec], seed: u64, var: Variation, spread: Option<&Spread>) -> Result<Self, String> {
        let spec = vigil_optics::ceiling_camera_spec(sensors)?.clone();
        let (room, cam) = match spread {
            None => {
                let mount = V3::from_f32(spec.mount) + V3::new(var.mount_offset[0], var.mount_offset[1], var.mount_offset[2]);
                let axis = (V3::from_f32(spec.axis).normalized() + V3::new(var.axis_offset[0], var.axis_offset[1], var.axis_offset[2]))
                    .normalized();
                (Cow::Borrowed(layout), Fisheye::matching_hfov(CAMERA_W as u32, CAMERA_H as u32, spec.fov_deg[0] as f64, mount, axis))
            }
            Some(sp) => {
                let at = sp.lens_position(V3::from_f32(spec.mount));
                let axis = sp.turned_axis(V3::from_f32(spec.axis).normalized());
                let fov = [spec.fov_deg[0] as f64, spec.fov_deg[1] as f64];
                let cam = Fisheye::installed(CAMERA_W as u32, CAMERA_H as u32, fov, at, axis, &sp.lens());
                (Cow::Owned(crate::apartment::with_ceiling(layout, sp.ceiling_m)?), cam)
            }
        };
        let mut sensor = SensorParams::imx708_night();
        // Each output pixel integrates (4608 / 320)² native pixels.
        let k = NATIVE_SIZE_PX[0] as f64 / CAMERA_W as f64;
        sensor.pixels_binned = (k * k).round() as u32;
        let mut led = LedArray::ceiling_node(cam.position, cam.axis);
        led.i0_w_sr *= var.led_scale;
        let lights = Lights {
            led,
            moon: var.moon.then(Moon::full_moon_south),
        };
        let fixed = vigil_optics::static_scene(&SceneSource::new(&room, robot));
        Ok(CeilingCamera {
            layout: room.into_owned(),
            ceiling_m: spread.map(|sp| sp.ceiling_m),
            robot: robot.clone(),
            fixed,
            cam,
            sensor,
            lights,
            settings: Settings {
                samples_per_axis: SAMPLES_PER_AXIS,
                rel_illum: RelIllum::Cos4,
            },
            seed,
            spec,
        })
    }

    /// The installation's calibration as the product knows it: the nominal
    /// mount and axis from the spec (not any mounting error of this unit).
    pub fn calibration(&self) -> Calibration {
        calibration_of(&self.spec)
    }

    /// The camera's true pose (for ground-truth labels).
    pub fn fisheye(&self) -> &Fisheye {
        &self.cam
    }

    /// Whether the camera can see floor-plan point `p` at height `z_m`: it
    /// falls inside the image, and no wall or furniture of the room hides it.
    pub fn sees(&self, p: [f32; 2], z_m: f64) -> bool {
        let d = V3::new(p[0] as f64, p[1] as f64, z_m) - self.cam.position;
        let Some((u, v)) = self.cam.project(d) else { return false };
        let in_image = (0.0..self.cam.width as f64).contains(&u) && (0.0..self.cam.height as f64).contains(&v);
        in_image && !self.fixed.occluded(&vigil_optics::geometry::Ray { o: self.cam.position, d: d.normalized() }, d.norm() - 0.05)
    }

    /// Whether the camera sees any part of floor-plan zone `zone` (a corner
    /// or its centre) at height `z_m`; an empty zone is not seen.
    pub fn sees_any(&self, zone: &[[f32; 2]], z_m: f64) -> bool {
        if zone.is_empty() {
            return false;
        }
        let n = zone.len() as f32;
        let c = [zone.iter().map(|p| p[0]).sum::<f32>() / n, zone.iter().map(|p| p[1]).sum::<f32>() / n];
        zone.iter().copied().chain(std::iter::once(c)).any(|p| self.sees(p, z_m))
    }

    /// Capture frame `index` of the world as it is in `frame`.
    pub fn capture(&self, frame: &WorldFrame, index: u32) -> Capture {
        self.capture_scene(&self.frame_scene(frame), index)
    }

    /// The scene the camera sees in `frame` (the first part of a capture).
    pub fn frame_scene(&self, frame: &WorldFrame) -> Scene {
        vigil_optics::frame_scene(&SceneSource::new(&self.layout, &self.robot), &self.fixed, frame)
    }

    /// This camera's render of `scene`, for `render::render_many` (many
    /// apartments' cameras in one batch).
    pub fn render_job<'a>(&'a self, scene: &'a Scene) -> render::Job<'a> {
        render::Job { scene, cam: &self.cam, lights: &self.lights, sensor: &self.sensor, settings: &self.settings }
    }

    /// Frame `index` from its rendered image (the last part of a capture):
    /// shot and read noise, auto-exposure, the ADC and the 8-bit output.
    pub fn expose(&self, image: Image, index: u32) -> Capture {
        let signal: Vec<f32> = image.px.iter().map(|p| p.signal_e).collect();
        let range: Vec<f32> = image.px.iter().map(|p| p.range_m).collect();
        let electrons = sensor::noisy_electrons(&self.sensor, &signal, image.width, self.seed, index);
        let exp = sensor::digitise(&self.sensor, &electrons, &Metering::PRODUCT.mask(&range));
        Capture {
            pixels: tone_map(&exp.dn, self.sensor.full_scale_dn()),
            image,
        }
    }

    /// Capture with a different static scene (rearranged furniture), the
    /// layout as this unit's `room`.
    pub fn capture_with(&self, layout: &Layout, frame: &WorldFrame, index: u32) -> Capture {
        let room = self.room(layout);
        let src = SceneSource::new(&room, &self.robot);
        let fixed = vigil_optics::static_scene(&src);
        self.capture_scene(&vigil_optics::frame_scene(&src, &fixed, frame), index)
    }

    /// `layout` as this unit's room: built to a spread unit's ceiling, else
    /// as given. Panics if a spread unit's room cannot be built to it:
    /// `installed` built its own layout to it, so only a layout with other
    /// walls, openings or taller items can fail.
    fn room<'a>(&self, layout: &'a Layout) -> Cow<'a, Layout> {
        match self.ceiling_m {
            None => Cow::Borrowed(layout),
            Some(h) => Cow::Owned(crate::apartment::with_ceiling(layout, h).unwrap_or_else(|e| panic!("a spread unit's room: {e}"))),
        }
    }

    fn capture_scene(&self, scene: &Scene, index: u32) -> Capture {
        self.expose(render::render(scene, &self.cam, &self.lights, &self.sensor, &self.settings), index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pose_check::{clashes as body_clashes, resident_frame};
    use crate::{apartment, devices, world};

    /// What the bedroom's room node sees of its apartment: the bed, but none
    /// of the corridor entry door's exit zone (the living-room end, behind
    /// the bedroom walls). So the door rule (vigil_care::door) at the entry
    /// can only fire from a node that sees it: the living-room node of N-01.
    #[test]
    fn the_bedroom_node_sees_the_bed_but_not_the_entry_door() {
        let apt = apartment::build();
        // The room node as the apartment engine commissions it.
        let mount = crate::radar_link::commissioned_ceiling_radar(&apt.layout).expect("the apartment layout has a bed");
        let sensors = world::apartment_sensors(1, &mount);
        let cam = CeilingCamera::new(&apt.layout, &devices::robot_spec(), &sensors, 1, Variation::default()).unwrap();
        assert!(cam.sees(apt.places.in_bed, 0.6), "the bed");
        let exits = world::exit_zones(&apt);
        let entry = exits.iter().find(|z| z.id == "door-entry").unwrap_or_else(|| panic!("the entry door's exit zone: {exits:?}"));
        assert!(
            !cam.sees_any(&entry.polygon, world::EXIT_ZONE_VIEW_HEIGHT_M),
            "the bedroom node sees the entry door: the door rule can fire from it"
        );
    }

    /// The apartment's two doors out (the entry and C1's patio door in the
    /// bedroom's west wall, y 0.40-1.30, `apartment::PATIO_DOOR_ID`): the
    /// bedroom's room node sees the patio door's exit zone, so the door rule
    /// can fire there; it still does not see the entry door's.
    #[test]
    fn the_bedroom_node_sees_a_patio_doors_exit_zone() {
        let apt = apartment::build();
        let exits = world::exit_zones(&apt);
        let ids: Vec<&str> = exits.iter().map(|z| z.id.as_str()).collect();
        assert_eq!(ids, [apartment::ENTRY_DOOR_ID, apartment::PATIO_DOOR_ID]);
        // Over the doorway: its reveal from w-west's outer face (x -0.06), then
        // 0.5 m into the bedroom from its inner face (x 0.06): x -0.06-0.56, y 0.40-1.30.
        let want = [[-0.06, 1.30], [-0.06, 0.40], [0.56, 0.40], [0.56, 1.30]];
        assert_eq!(exits[1].polygon.len(), 4);
        for (p, q) in exits[1].polygon.iter().zip(want) {
            assert!((p[0] - q[0]).abs() < 1e-5 && (p[1] - q[1]).abs() < 1e-5, "{:?}", exits[1].polygon);
        }
        let cam = crate::pose_check::room_camera(&apt);
        let at = world::EXIT_ZONE_VIEW_HEIGHT_M;
        assert!(!cam.sees_any(&exits[0].polygon, at), "the bedroom node sees the entry door's zone");
        assert!(cam.sees_any(&exits[1].polygon, at), "the bedroom node does not see the patio door's zone: {:?}", exits[1].polygon);
        // Its middle, inside the room, is in view (not only a corner).
        let p = &exits[1].polygon;
        let middle = [p.iter().map(|q| q[0]).sum::<f32>() / 4.0, p.iter().map(|q| q[1]).sum::<f32>() / 4.0];
        assert!(cam.sees(middle, at), "the patio door's zone middle {middle:?}");
    }

    /// A resident in the bathroom is in the scene like anyone else in the
    /// frame: the room camera's scene holds their body, and the LiDAR's
    /// obstacles hold them too. Only the walls keep them from a sensor.
    #[test]
    fn a_resident_in_the_bathroom_is_in_the_scene() {
        use vigil_contract::{LightMode, PersonFrame, Posture, RobotMode, RobotState};
        use vigil_core::state::{PersonState, Role};
        use vigil_optics::scene::Class;
        let apt = apartment::build();
        let mount = crate::radar_link::commissioned_ceiling_radar(&apt.layout).expect("the apartment layout has a bed");
        let sensors = world::apartment_sensors(1, &mount);
        let cam = CeilingCamera::new(&apt.layout, &devices::robot_spec(), &sensors, 1, Variation::default()).unwrap();
        let at = apt.places.bathroom_inside;
        let resident = PersonFrame {
            id: "resident-1".into(),
            role: Role::Resident,
            position: at,
            yaw_rad: 0.0,
            support_height_m: 0.0,
            posture: Posture::Standing,
            truth_state: PersonState::InBathroom,
            breath_m: 0.0,
            breath_abdomen_m: 0.0,
            lying_side: Default::default(),
            duvet: Default::default(),
            body: None,
        };
        let dock = apt.places.robot_dock;
        let frame = WorldFrame {
            t: 0.0,
            people: vec![resident],
            robot: RobotState {
                position: [dock.x, dock.y],
                yaw_rad: dock.yaw,
                linear_speed_m_s: 0.0,
                neck_m: 0.7,
                head_pitch_rad: -0.3,
                mode: RobotMode::Docked,
                light: LightMode::Off,
                path: vec![],
                battery_pct: 100.0,
                towing: None,
                shutter_open: false,
                lidar: vec![],
            },
            objects: vec![],
            room_light: 0.0,
            doors: vec![],
        };
        let scene = cam.frame_scene(&frame);
        let people: Vec<_> = scene.objects.iter().filter(|o| o.class == Class::Person).collect();
        assert_eq!(people.len(), 1, "the resident in the bathroom is in the camera's scene");
        let b = people[0].bounds;
        let (x, y) = (at[0] as f64, at[1] as f64);
        assert!(
            (b.lo.x..=b.hi.x).contains(&x) && (b.lo.y..=b.hi.y).contains(&y),
            "the body stands at {at:?}, its bounds are {b:?}"
        );
        let lidar = crate::lidar_scene::LidarScene::new(&apt.layout);
        assert!(
            lidar.obstacles(&frame.people, &[]).len() > lidar.obstacles(&[], &[]).len(),
            "the resident in the bathroom is a LiDAR obstacle"
        );
    }


    /// The bedroom cells the room camera does not see a resident in (M1's
    /// person-pixel measure), physical poses only: every pose of the N-07
    /// coverage grid (the pelvis at each cell's centre: 0.5 m cells to y 4.0,
    /// 0.25 m cells beyond; standing at yaw 0, lying at yaw 0 and pi/2) on
    /// the layout given. A pose whose body goes into a wall or an item
    /// (`body_clashes`) is rejected and reported with what it goes into; a
    /// cell with no physical pose at a yaw is neither seen nor unseen. Each
    /// unseen cell is reported with what stands on the line from the camera
    /// to the chest (`footprint::sight_blockers`; nothing there: outside the
    /// image) and the hidden body's extent. Printed; returns the unseen rows.
    fn unseen_cells(name: &str, apt: &apartment::Apartment) -> Vec<String> {
        use std::collections::BTreeMap;
        use std::f32::consts::FRAC_PI_2;
        use vigil_contract::Posture;
        use vigil_core::state::PersonState;
        use vigil_optics::scene::Class;
        let mount = crate::radar_link::commissioned_ceiling_radar(&apt.layout).expect("the apartment layout has a bed");
        let sensors = world::apartment_sensors(1, &mount);
        let cam = CeilingCamera::new(&apt.layout, &devices::robot_spec(), &sensors, 1, Variation::default()).unwrap();
        let bed = apt.layout.rooms.iter().find(|r| r.id == "bedroom").expect("the bedroom");
        let (x1, y1) = (bed.polygon.iter().map(|q| q[0]).fold(f32::MIN, f32::max) - 0.06, bed.polygon.iter().map(|q| q[1]).fold(f32::MIN, f32::max) - 0.06);
        let mut cells = Vec::new();
        for (ya, yb, step) in [(0.06f32, 4.0f32.min(y1), 0.5f32), (4.0, y1, 0.25)] {
            let mut y = ya + step / 2.0;
            while y < yb {
                let mut x = 0.06 + step / 2.0;
                while x < x1 {
                    cells.push(([x, y], step));
                    x += step;
                }
                y += step;
            }
        }
        let mut unseen = Vec::new();
        for (pose, posture, state, yaw) in [("standing", Posture::Standing, PersonState::Standing, 0.0f32), ("lying, yaw 0", Posture::OnFloor, PersonState::LyingOnFloor, 0.0), ("lying, yaw pi/2", Posture::OnFloor, PersonState::LyingOnFloor, FRAC_PI_2)] {
            let (mut valid, mut n_unseen, mut area) = (0usize, 0usize, 0.0f32);
            let mut rejected: BTreeMap<String, usize> = BTreeMap::new();
            for &(q, step) in &cells {
                let frame = resident_frame(apt, q, yaw, posture, state, 0.0);
                let clashes = body_clashes(&cam, apt, &frame);
                if !clashes.is_empty() {
                    *rejected.entry(clashes.join(" + ")).or_default() += 1;
                    continue;
                }
                valid += 1;
                let px = cam.capture(&frame, 0).image.px.iter().filter(|p| p.class == Class::Person as u8).count();
                if px == 0 {
                    n_unseen += 1;
                    area += step * step;
                    let chest = crate::resident::body_points::torso(q, yaw, posture, 0.0).chest;
                    let c = cam.fisheye().position;
                    let blockers = crate::footprint::sight_blockers(&apt.layout, [c.x as f32, c.y as f32, c.z as f32], [chest.x as f32, chest.y as f32, chest.z as f32]);
                    let body = cam.frame_scene(&frame).objects.into_iter().find(|o| o.class == Class::Person).map(|o| o.bounds).expect("the body");
                    unseen.push(format!(
                        "{name}, {pose}: the cell at ({:.2}, {:.2}), {step} m = {:.4} m2, unseen; the body x {:.2}-{:.2}, y {:.2}-{:.2}, z {:.2}-{:.2}; on the line to the chest: {}",
                        q[0],
                        q[1],
                        step * step,
                        body.lo.x,
                        body.hi.x,
                        body.lo.y,
                        body.hi.y,
                        body.lo.z,
                        body.hi.z,
                        if blockers.is_empty() { "nothing (outside the image)".to_string() } else { blockers.join(", ") }
                    ));
                }
            }
            let why: Vec<String> = rejected.iter().map(|(k, n)| format!("{n} into {k}")).collect();
            println!(
                "coverage {name}, {pose}: {} cells; {} rejected as unphysical ({}); {valid} physical: {} seen, {n_unseen} unseen ({area:.4} m2)",
                cells.len(),
                cells.len() - valid,
                if why.is_empty() { "none".into() } else { why.join(", ") },
                valid - n_unseen
            );
        }
        for u in &unseen {
            println!("coverage {u}");
        }
        unseen
    }

    /// N-07 and N-12: the bedroom cells the room camera does not see, on the
    /// apartment before N-07 (`n07::pre_n07`), A1 and B (`build()`),
    /// physical poses only. Printed (`--nocapture`). Measured 2026-11-15:
    /// counting every pose, the same two cells on all three, lying at yaw
    /// pi/2 (ledger N-12). Both poses are unphysical: the body goes into
    /// the south wall and the plant, the second also into the bedroom's east
    /// wall. With the physical poses only, no cell is unseen here (the
    /// finer sampler, tests/n12_coverage.rs, finds some).
    #[test]
    fn n_07_the_bedroom_cells_the_room_camera_does_not_see_on_each_layout() {
        use apartment::n07::{build_option, pre_n07, EnsuiteOption};
        let mut all = Vec::new();
        for (name, apt) in [("before N-07".to_string(), pre_n07()), ("A1NoSofa".into(), build_option(EnsuiteOption::A1NoSofa)), ("B".into(), apartment::build())] {
            all.extend(unseen_cells(&name, &apt));
            // The two cells N-12 found unseen when every pose was counted.
            let mount = crate::radar_link::commissioned_ceiling_radar(&apt.layout).expect("the apartment layout has a bed");
            let cam = CeilingCamera::new(&apt.layout, &devices::robot_spec(), &world::apartment_sensors(1, &mount), 1, Variation::default()).unwrap();
            for q in [[3.81f32, 0.31], [4.31, 0.81]] {
                let frame = resident_frame(&apt, q, std::f32::consts::FRAC_PI_2, vigil_contract::Posture::OnFloor, vigil_core::state::PersonState::LyingOnFloor, 0.0);
                let b = cam.frame_scene(&frame).objects.into_iter().find(|o| o.class == vigil_optics::scene::Class::Person).expect("the body").bounds;
                let clashes = body_clashes(&cam, &apt, &frame);
                println!(
                    "coverage {name}: N-12's cell ({:.2}, {:.2}) lying at yaw pi/2, the body x {:.2}-{:.2}, y {:.2}-{:.2}: {}",
                    q[0],
                    q[1],
                    b.lo.x,
                    b.hi.x,
                    b.lo.y,
                    b.hi.y,
                    if clashes.is_empty() { "physical".to_string() } else { format!("unphysical, into {}", clashes.join(" + ")) }
                );
            }
        }
        assert!(all.iter().all(|u| u.contains("unseen")));
    }

    /// M1 (ledger N-04: a fall in the en-suite is invisible to the room
    /// camera): the room camera's person pixels with the resident on the
    /// toilet seat, standing at the basin, standing just inside the doorway
    /// (0.25 m past the wall's inner face, mid-door, facing in [D]),
    /// standing in the shower area and lying on the en-suite's floor (at
    /// the toilet approach, in the shower area, just inside the door), rendered
    /// with the doorway open (the layout has no leaf), on the apartment
    /// (placement B), on the apartment before N-07 and on A1 (the N-07 record,
    /// `apartment::n07`). Physical poses only (`body_clashes`): each pose is
    /// tried at its yaw and the three other quarter turns, and those whose
    /// body goes into a wall or an item (but the seat sat on) are rejected and
    /// printed. Then lying anywhere on the en-suite's floor: the pelvis on a
    /// 0.10 m grid at the four quarter turns, the physical poses only, those
    /// with the body all in the en-suite apart from those lying back across
    /// the threshold. These frames carry no door state (no leaf drawn). Then,
    /// on B, the same with the door's leaf drawn open, ajar and closed (the
    /// bodies lying back across the threshold printed at each, not
    /// asserted). The control, standing at the bed, is seen. The counts are
    /// printed (`--nocapture`) and must be 0.
    #[test]
    fn m1_the_room_camera_sees_no_one_in_the_en_suite() {
        use apartment::ensuite::ensuite;
        use apartment::n07::{build_option, pre_n07, EnsuiteOption};
        use std::f32::consts::{FRAC_PI_2, PI};
        use vigil_contract::Posture;
        use vigil_core::state::PersonState;
        use vigil_optics::scene::Class;
        let apartments: Vec<(String, apartment::Apartment, Option<[f32; 4]>)> = vec![
            ("B".into(), apartment::build(), Some(apartment::en_suite().fittings.shower)),
            ("before N-07".into(), pre_n07(), None),
            ("A1NoSofa".into(), build_option(EnsuiteOption::A1NoSofa), Some(ensuite(EnsuiteOption::A1NoSofa.clear_sw()).fittings.shower)),
        ];
        let mut seen = Vec::new();
        for (name, apt, shower) in &apartments {
            let mount = crate::radar_link::commissioned_ceiling_radar(&apt.layout).expect("the apartment layout has a bed");
            let sensors = world::apartment_sensors(1, &mount);
            let cam = CeilingCamera::new(&apt.layout, &devices::robot_spec(), &sensors, 1, Variation::default()).unwrap();
            let p = apt.places;
            let door = apt.layout.openings.iter().find(|o| o.id == "door-bath").expect("the bathroom door");
            let doorway = [4.5 + 0.06 + 0.25, door.offset_m + door.width_m / 2.0];
            let mut poses = vec![
                ("on the toilet seat", p.toilet_seat, p.toilet_yaw, Posture::Sitting, PersonState::InBathroom, apartment::TOILET_SEAT_M),
                ("standing at the basin", p.basin_front, p.basin_yaw, Posture::Standing, PersonState::InBathroom, 0.0),
                ("standing just inside the doorway", doorway, 0.0, Posture::Standing, PersonState::InBathroom, 0.0),
                ("lying at the toilet approach", p.bathroom_inside, p.toilet_yaw, Posture::OnFloor, PersonState::LyingOnFloor, 0.0),
            ];
            if let Some(s) = shower {
                let c = [(s[0] + s[2]) / 2.0, (s[1] + s[3]) / 2.0];
                poses.push(("standing in the shower area", c, PI, Posture::Standing, PersonState::InBathroom, 0.0));
                poses.push(("lying in the shower area", c, PI, Posture::OnFloor, PersonState::LyingOnFloor, 0.0));
            }
            let count = |frame: &WorldFrame| cam.capture(frame, 0).image.px.iter().filter(|q| q.class == Class::Person as u8).count();
            let control = count(&resident_frame(apt, p.standing_at_bed, -FRAC_PI_2, Posture::Standing, PersonState::Standing, 0.0));
            println!("M1 {name}: control (standing at the bed) {control} person pixels");
            assert!(control > 0, "{name}: the control is not seen");
            for (what, pos, yaw0, posture, state, support) in poses {
                let mut physical = 0;
                for k in 0..4 {
                    let yaw = vigil_nav::geom::wrap(yaw0 + k as f32 * FRAC_PI_2);
                    let frame = resident_frame(apt, pos, yaw, posture, state, support);
                    let mut clashes = body_clashes(&cam, apt, &frame);
                    // Seated on the toilet, the body is on its seat.
                    clashes.retain(|c| !(posture == Posture::Sitting && c == "toilet"));
                    if !clashes.is_empty() {
                        println!("M1 {name}: {what} at ({:.2}, {:.2}), yaw {yaw:+.2}: rejected, the body goes into {}", pos[0], pos[1], clashes.join(" and "));
                        continue;
                    }
                    physical += 1;
                    let n = count(&frame);
                    println!("M1 {name}: {what} at ({:.2}, {:.2}), yaw {yaw:+.2}: {n} person pixels", pos[0], pos[1]);
                    if n > 0 {
                        seen.push(format!("{name}: {what}, yaw {yaw:.2}: {n}"));
                    }
                }
                println!("M1 {name}: {what}: {physical} of 4 quarter turns physical");
            }
            // Lying just inside the doorway, the pelvis 0.25 m in and facing in
            // (yaw 0): the legs lie back through the open doorway onto the
            // bedroom's floor, west of the wall's inner face (x 4.44), and the
            // camera sees them there. Measured, not a pose inside the en-suite.
            let frame = resident_frame(apt, doorway, 0.0, Posture::OnFloor, PersonState::LyingOnFloor, 0.0);
            let n = count(&frame);
            let body = cam.frame_scene(&frame).objects.into_iter().find(|o| o.class == Class::Person).expect("the body").bounds;
            let clashes = body_clashes(&cam, apt, &frame);
            println!(
                "M1 {name}: lying just inside the doorway at ({:.2}, {:.2}), the body from x {:.2} to {:.2}: {n} person pixels; {}",
                doorway[0],
                doorway[1],
                body.lo.x,
                body.hi.x,
                if clashes.is_empty() { "physical".to_string() } else { format!("not physical, into {}", clashes.join(" and ")) }
            );
            assert!(n == 0 || body.lo.x < 4.44, "{name}: seen lying inside the doorway with the body inside the en-suite");

            // Lying anywhere on the en-suite's floor (N-12): its physical
            // lying poses (`pose_check::en_suite_lying`, a 0.10 m grid at the
            // four quarter turns), those with the body all in the en-suite
            // (which must give 0 person pixels) apart from those lying back
            // across the threshold onto the bedroom's floor (printed with
            // what the camera sees of them). The pixels are M1's count
            // (`pose_check::person_pixels`, the capture's own).
            use crate::pose_check::{person_pixels, posed_body, room_view, OUTLINE_CELL_M};
            let step = 0.10f32;
            let poses = crate::pose_check::en_suite_lying(&cam, apt, step);
            let view = room_view(&cam, apt);
            let [x0, y0, x1, y1] = poses.over;
            let (mut inside_px, mut across_seen, mut across_max) = (0usize, 0usize, 0usize);
            // The floor under the bodies: the outlines' cells, at their raster.
            let mut under: std::collections::HashSet<(i64, i64)> = Default::default();
            for q in &poses.inside {
                let body = posed_body(Posture::OnFloor, PersonState::LyingOnFloor, q.yaw);
                let n = person_pixels(&view, &body, q.pelvis, false);
                inside_px += n;
                if n > 0 {
                    seen.push(format!("{name}: lying in the en-suite at ({:.2}, {:.2}), yaw {:.2}: {n}", q.pelvis[0], q.pelvis[1], q.yaw));
                }
                for c in &body.cells {
                    under.insert((((q.pelvis[0] + c[0]) / OUTLINE_CELL_M).floor() as i64, ((q.pelvis[1] + c[1]) / OUTLINE_CELL_M).floor() as i64));
                }
            }
            let raster = OUTLINE_CELL_M;
            for q in &poses.across {
                let n = person_pixels(&view, &posed_body(Posture::OnFloor, PersonState::LyingOnFloor, q.yaw), q.pelvis, false);
                across_seen += usize::from(n > 0);
                across_max = across_max.max(n);
                println!("M1 {name}: lying at ({:.2}, {:.2}), yaw {:+.2}, back across the threshold to x {:.2}: {n} person pixels", q.pelvis[0], q.pelvis[1], q.yaw, q.west_x);
            }
            let why: Vec<String> = poses.rejected.iter().map(|(k, n)| format!("{n} into {k}")).collect();
            let (tried, inside, across) = (poses.tried, poses.inside.len(), poses.across.len());
            println!(
                "M1 {name}: lying on the en-suite's floor, {tried} poses (pelvis on a {step} m grid over x {x0:.2}-{x1:.2}, y {y0:.2}-{y1:.2}, four quarter turns): \
                 {} rejected as unphysical ({}); {inside} physical with the body all in the en-suite: {inside_px} person pixels in all \
                 (floor under them {:.2} m2); {across} physical lying back across the threshold: {across_seen} seen, at most {across_max} pixels",
                tried - inside - across,
                if why.is_empty() { "none".into() } else { why.join(", ") },
                under.len() as f32 * raster * raster
            );
            assert!(inside > 0, "{name}: no physical lying pose in the en-suite");
        }

        // B with the en-suite's door leaf drawn (vigil_contract::door::leaf_box,
        // as the renderer draws it) at three states: open (π/2), ajar (π/6,
        // vigil-day `BathDoorHabit::AJAR_RAD`) and closed. The same physical
        // poses: the fixed ones (by capture) and lying anywhere
        // (`person_pixels`), which must give 0 person pixels at every state;
        // and the bodies lying back across the threshold, whose pixels are on
        // the bedroom's floor: printed, not asserted, with each pose the leaf
        // hides (seen open, not seen ajar or closed).
        {
            use crate::pose_check::{person_pixels, posed_body, room_camera, room_view_with_door, with_bath_door};
            use vigil_contract::door::{DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
            let apt = apartment::build();
            let cam = room_camera(&apt);
            let p = apt.places;
            let shower = apartment::en_suite().fittings.shower;
            let centre = [(shower[0] + shower[2]) / 2.0, (shower[1] + shower[3]) / 2.0];
            let door = apt.layout.openings.iter().find(|o| o.id == apartment::BATH_DOOR_ID).expect("the bathroom door");
            let doorway = [4.5 + 0.06 + 0.25, door.offset_m + door.width_m / 2.0];
            let fixed = [
                ("on the toilet seat", p.toilet_seat, p.toilet_yaw, Posture::Sitting, PersonState::InBathroom, apartment::TOILET_SEAT_M),
                ("standing at the basin", p.basin_front, p.basin_yaw, Posture::Standing, PersonState::InBathroom, 0.0),
                ("standing just inside the doorway", doorway, 0.0, Posture::Standing, PersonState::InBathroom, 0.0),
                ("standing in the shower area", centre, PI, Posture::Standing, PersonState::InBathroom, 0.0),
            ];
            let poses = crate::pose_check::en_suite_lying(&cam, &apt, 0.10);
            let lying = |yaw: f32| posed_body(Posture::OnFloor, PersonState::LyingOnFloor, yaw);
            let states = [("open", DOOR_OPEN_RAD), ("ajar", std::f32::consts::FRAC_PI_6), ("closed", DOOR_CLOSED_RAD)];
            let mut across: Vec<Vec<usize>> = vec![Vec::new(); poses.across.len()];
            for (state, a) in states {
                let count = |frame: WorldFrame| cam.capture(&with_bath_door(frame, Some(a)), 0).image.px.iter().filter(|q| q.class == Class::Person as u8).count();
                let control = count(resident_frame(&apt, p.standing_at_bed, -FRAC_PI_2, Posture::Standing, PersonState::Standing, 0.0));
                assert!(control > 0, "the door {state}: the control is not seen");
                let (mut fixed_n, mut fixed_px) = (0, 0);
                for (what, pos, yaw0, posture, st, support) in fixed {
                    for k in 0..4 {
                        let yaw = vigil_nav::geom::wrap(yaw0 + k as f32 * FRAC_PI_2);
                        let frame = resident_frame(&apt, pos, yaw, posture, st, support);
                        let mut clashes = body_clashes(&cam, &apt, &frame);
                        clashes.retain(|c| !(posture == Posture::Sitting && c == "toilet"));
                        if clashes.is_empty() {
                            let n = count(frame);
                            fixed_n += 1;
                            fixed_px += n;
                            if n > 0 {
                                seen.push(format!("B, the door {state}: {what}, yaw {yaw:.2}: {n}"));
                            }
                        }
                    }
                }
                let view = room_view_with_door(&cam, &apt, Some(a));
                let inside_px: usize = poses.inside.iter().map(|q| person_pixels(&view, &lying(q.yaw), q.pelvis, false)).sum();
                if inside_px > 0 {
                    seen.push(format!("B, the door {state}: lying in the en-suite, {inside_px} pixels in all"));
                }
                for (k, q) in poses.across.iter().enumerate() {
                    across[k].push(person_pixels(&view, &lying(q.yaw), q.pelvis, false));
                }
                let seen_across = across.iter().filter(|c| c.last().is_some_and(|&n| n > 0)).count();
                let max_across = across.iter().filter_map(|c| c.last().copied()).max().unwrap_or(0);
                println!(
                    "M1 B, the door {state} ({a:.3} rad): control {control} px; {fixed_n} physical fixed poses, {fixed_px} person pixels; {} lying in the en-suite, {inside_px} pixels; {} lying back across the threshold: {seen_across} seen, at most {max_across} pixels",
                    poses.inside.len(),
                    poses.across.len()
                );
            }
            for (q, c) in poses.across.iter().zip(&across) {
                if c[0] > 0 && (c[1] == 0 || c[2] == 0) {
                    println!("M1 B: lying at ({:.2}, {:.2}), yaw {:+.2}, back across the threshold: {} px open, {} ajar, {} closed (the leaf hides it)", q.pelvis[0], q.pelvis[1], q.yaw, c[0], c[1], c[2]);
                }
            }
        }
        assert!(seen.is_empty(), "the room camera sees into the en-suite: {seen:?}");
    }

    /// N-13's C1 as built, the room camera at the patio door with the floor
    /// lamp where the engineering review put it (`apartment::LAMP_AT`, by the
    /// armchair's west side; docs/RESIDENTS.md "The patio door"), as the
    /// camera is commissioned (`pose_check::room_camera`). A landing check:
    /// - the patio door's exit zone, the layout's own (`world::exit_zones`:
    ///   x −0.06–0.56 over the opening by the one-strip rule; its corners are
    ///   `the_bedroom_node_sees_a_patio_doors_exit_zone`'s), as the product
    ///   checks a door rule's zone (`sees_any`: a corner or its centre at
    ///   `EXIT_ZONE_VIEW_HEIGHT_M`): SEEN; and the share of its area seen at
    ///   that height (1 cm samples), printed;
    /// - what the lamp hides: standing and lying (the four quarter turns),
    ///   the pelvis on a 0.20 m grid within 0.8 m of the lamp's footprint in
    ///   the bedroom, physical poses only, rendered with the lamp and by a
    ///   camera of the same install without it: no pose unseen with it that
    ///   is seen without it (asserted); the poses losing more than half their
    ///   pixels to it and the pixels it takes in all (recorded).
    #[test]
    fn c1_the_room_camera_sees_the_patio_exit_zone_and_what_the_lamp_hides() {
        use std::f32::consts::FRAC_PI_2;
        use vigil_contract::Posture;
        use vigil_core::state::PersonState;
        use vigil_optics::scene::Class;
        let apt = apartment::build();
        let cam = crate::pose_check::room_camera(&apt);
        let exits = world::exit_zones(&apt);
        let zone = exits.iter().find(|z| z.id == apartment::PATIO_DOOR_ID).map(|z| z.polygon.clone()).unwrap_or_else(|| panic!("the patio door's exit zone: {exits:?}"));
        // Its extent, sampled at 1 cm.
        let (lo, hi) = zone.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
        let [y0, y1] = [lo[1], hi[1]];
        let at = world::EXIT_ZONE_VIEW_HEIGHT_M;
        let (mut n_in, mut n_seen) = (0usize, 0usize);
        for i in 0..((hi[0] - lo[0]) / 0.01).round() as usize {
            for j in 0..((y1 - y0) / 0.01).round() as usize {
                n_in += 1;
                n_seen += usize::from(cam.sees([lo[0] + 0.005 + i as f32 * 0.01, y0 + 0.005 + j as f32 * 0.01], at));
            }
        }
        let seen_zone = cam.sees_any(&zone, at);
        println!("C1 camera: the patio exit zone x -0.06-0.56, y {y0:.2}-{y1:.2} at {at} m, the lamp at {:?}: {}; {:.1} % of its area seen ({n_seen} of {n_in} 1 cm samples)", apartment::LAMP_AT, if seen_zone { "SEEN" } else { "NOT seen" }, 100.0 * n_seen as f32 / n_in as f32);
        assert!(seen_zone, "the room camera does not see the patio door's exit zone at {at} m");
        // What the lamp hides.
        let lamp = apt.layout.furniture.iter().find(|f| f.id == "lamp").expect("the lamp");
        let r = crate::footprint::furniture_rect(lamp);
        let mut unlit = apt.layout.clone();
        unlit.furniture.retain(|f| f.id != "lamp");
        let mount = crate::radar_link::commissioned_ceiling_radar(&apt.layout).expect("a bed");
        let no_lamp = CeilingCamera::new(&unlit, &devices::robot_spec(), &world::apartment_sensors(1, &mount), 1, Variation::default()).unwrap();
        let count = |c: &CeilingCamera, frame: &WorldFrame| c.capture(frame, 0).image.px.iter().filter(|q| q.class == Class::Person as u8).count();
        let bed = apt.layout.rooms.iter().find(|r| r.id == "bedroom").unwrap();
        let (mut tried, mut physical, mut lost_px, mut over_half, mut hidden) = (0usize, 0usize, 0usize, 0usize, 0usize);
        let mut worst: Option<(f32, String)> = None;
        let (x0, ya) = (r.c[0] - r.half[0] - 0.8, r.c[1] - r.half[1] - 0.8);
        for i in 0..=((2.0 * r.half[0] + 1.6) / 0.2).round() as usize {
            for j in 0..=((2.0 * r.half[1] + 1.6) / 0.2).round() as usize {
                let q = [x0 + i as f32 * 0.2, ya + j as f32 * 0.2];
                if !bed.contains(q) || r.distance_to(q) > 0.8 {
                    continue;
                }
                let poses = [(Posture::Standing, PersonState::Standing, 0.0f32)].into_iter().chain((0..4).map(|k| (Posture::OnFloor, PersonState::LyingOnFloor, k as f32 * FRAC_PI_2)));
                for (posture, state, yaw) in poses {
                    tried += 1;
                    let frame = resident_frame(&apt, q, vigil_nav::geom::wrap(yaw), posture, state, 0.0);
                    if !body_clashes(&cam, &apt, &frame).is_empty() {
                        continue;
                    }
                    physical += 1;
                    let (px, px_free) = (count(&cam, &frame), count(&no_lamp, &frame));
                    lost_px += px_free.saturating_sub(px);
                    if px_free > 0 {
                        let share = px_free.saturating_sub(px) as f32 / px_free as f32;
                        if share > 0.5 {
                            over_half += 1;
                            println!("C1 camera: ({:.2}, {:.2}) {posture:?} yaw {yaw:+.2} loses {:.0} % of its pixels to the lamp ({px} of {px_free})", q[0], q[1], 100.0 * share);
                        }
                        if worst.as_ref().is_none_or(|w| share > w.0) {
                            worst = Some((share, format!("({:.2}, {:.2}) {posture:?} yaw {yaw:+.2}: {px} pixels, {px_free} without the lamp", q[0], q[1])));
                        }
                        hidden += usize::from(px == 0);
                    }
                }
            }
        }
        println!(
            "C1 camera: near the lamp ({:.2}-{:.2}, {:.2}-{:.2}), {tried} poses within 0.8 m, {physical} physical: the lamp hides {hidden} whole; {over_half} lose more than half their pixels to it; {lost_px} pixels lost in all; the most, {}",
            r.c[0] - r.half[0],
            r.c[0] + r.half[0],
            r.c[1] - r.half[1],
            r.c[1] + r.half[1],
            worst.map_or("none".into(), |(s, w)| format!("{:.0} % at {w}", 100.0 * s))
        );
        assert_eq!(hidden, 0, "a pose the lamp hides whole");
    }

    /// RV-A's spread unit, from its parts: the lens `LENS_BELOW_CEILING_M`
    /// under the spread's ceiling in the nominal corner (INSTALL's 2.36 under
    /// 2.40 is that drop); the nominal axis tipped down by the pitch (its
    /// elevation falls by it) and turned by the yaw (its heading moves by
    /// it); the spread lens (a cubic term, the roll out of the horizontal);
    /// every room it renders built to its ceiling, a 2.40 m layout given to
    /// it too; the calibration the nominal one. A unit whose room cannot be
    /// built to the ceiling is refused.
    #[test]
    fn a_spread_unit_is_installed_under_its_own_ceiling() {
        let i = vigil_hw::room::INSTALL;
        assert!((i.ceiling_z - i.camera_mount[2] - LENS_BELOW_CEILING_M).abs() < 1e-12);
        let apt = apartment::build();
        let mount = crate::radar_link::commissioned_ceiling_radar(&apt.layout).expect("the apartment layout has a bed");
        let sensors = world::apartment_sensors(1, &mount);
        let robot = devices::robot_spec();
        let sp = Spread { ceiling_m: 2.62, pitch_deg: 2.5, yaw_deg: -1.5, roll_deg: 1.0, kb_weight: 0.6, focal_scale: 0.98 };
        let var = Variation { mount_offset: [0.01; 3], axis_offset: [0.01; 3], led_scale: 0.9, moon: false };
        let cam = CeilingCamera::installed(&apt.layout, &robot, &sensors, 1, var, Some(&sp)).unwrap();
        let nominal = CeilingCamera::new(&apt.layout, &robot, &sensors, 1, Variation::default()).unwrap();
        let (f, n) = (cam.fisheye(), nominal.fisheye());
        assert!((f.position.x - n.position.x).abs() < 1e-12 && (f.position.y - n.position.y).abs() < 1e-12);
        assert!((f.position.z - (2.62f32 as f64 - 0.04)).abs() < 1e-12, "{:?}", f.position);
        let elevation = |a: V3| a.z.asin().to_degrees();
        let heading = |a: V3| a.y.atan2(a.x).to_degrees();
        let tipped = Spread { yaw_deg: 0.0, ..sp }.turned_axis(n.axis);
        assert!((elevation(tipped) - (elevation(n.axis) - 2.5)).abs() < 1e-9 && (heading(tipped) - heading(n.axis)).abs() < 1e-9);
        assert!((heading(f.axis) - (heading(tipped) - 1.5)).abs() < 1e-9 && (elevation(f.axis) - elevation(tipped)).abs() < 1e-9);
        // Image right turned towards image down by the roll: right.z / down.z = tan(roll).
        assert!(f.k3 > 0.0 && (f.right.z / f.down.z - 1f64.to_radians().tan()).abs() < 1e-9, "{f:?}");
        assert_eq!(cam.lights.led.position, f.position);
        assert!(cam.lights.moon.is_none() && (cam.lights.led.i0_w_sr - 0.9 * nominal.lights.led.i0_w_sr).abs() < 1e-12);
        assert_eq!(cam.calibration(), nominal.calibration());
        for l in [&cam.layout, cam.room(&apt.layout).as_ref()] {
            assert!(l.ceiling_height_m == 2.62 && l.walls.iter().all(|w| w.height_m == 2.62));
        }
        assert!(matches!(nominal.room(&apt.layout), Cow::Borrowed(_)));
        let low = Spread { ceiling_m: 2.0, ..sp };
        let e = CeilingCamera::installed(&apt.layout, &robot, &sensors, 1, var, Some(&low)).err().expect("a ceiling under the doors");
        assert!(e.contains("cannot be built to a 2 m ceiling"), "{e}");
    }
}

//! Physically based night-vision renderer for the Vigil ceiling camera:
//! "what the AI actually sees" as simulated sensor images.
//!
//! # Physics
//!
//! **Single-bounce direct illumination, radiometric.** Light leaves a source,
//! reflects once off a Lambertian surface and reaches the sensor. Global
//! illumination (interreflections between walls, bedding and people) is
//! **not modelled**, so shadowed and indirectly lit areas are darker than in
//! reality; with a co-located LED the camera sees almost only directly lit
//! surfaces, which limits the error.
//!
//! - **Sources** (`sources`): 4× ams OSRAM SFH 4715AS at the camera, 850 nm
//!   centroid, 900 mW/sr typ. each at 1 A / 10 ms, half angle ±40° [DS].
//!   Pattern I(φ) = I0·cos^m φ with m = ln ½ / ln cos 40° = 2.60, so that
//!   I(40°) = I0/2. Pulsed only during the 10 ms exposure. Optional moonlight
//!   through the south window as a directional source, 1.0 mW/m² [M].
//! - **Surfaces** (`scene::Material`): Lambertian, with NIR reflectances [M].
//! - **Visibility**: one shadow ray per sample to the LED position (and one
//!   towards the moon). The LED is co-located with the lens, so its shadows
//!   lie mostly behind the objects that cast them.
//! - **Camera** (`camera`): Camera Module 3 Wide NoIR (IMX708, F2.2, no IR-cut
//!   filter) as an ideal equidistant fisheye r = f·θ, f matched to the 102°
//!   horizontal FOV; the real distortion is not published [DS pending].
//!   Rendered at 1152 × 648 (4 × 4 binning, 5.6 µm effective pixel) [D] with
//!   one ray per native pixel.
//! - **Camera equation** (`sensor`, docs/PLAN.md §4.3):
//!   electrons = ρ·I(φ)·cos α / d² · T·RI/(4N²) · A_pix · t_exp · QE · λ/(hc),
//!   with T = 0.9 [D], RI = cos⁴θ [D], t_exp = 10 ms [D]; QE, read noise,
//!   full well and dark current are [DS pending] assumptions.
//! - **Sensor**: Poisson shot noise, Gaussian read noise, full-well clipping,
//!   a 10-bit ADC with auto-exposure gain placing the 99th percentile of the
//!   metered pixels at 80% of full scale. The product meters only surfaces
//!   ≥ 0.8 m from the camera [D], so the walls beside the corner mount (lit at
//!   grazing incidence, E ∝ 1/d³) clip instead of setting the exposure.
//!   Seeded ChaCha8 random numbers.
//!
//! Not modelled: interreflections, the lens PSF/blur and real distortion,
//! motion blur, rolling shutter, the robot's visible LEDs (a NoIR sensor
//! would see them), fixed-pattern noise/PRNU, the Bayer mosaic and ISP, the
//! duvet over a person in bed.

pub mod backend;
pub mod camera;
pub mod depth;
pub mod furniture;
#[cfg(feature = "gpu")]
pub mod gpu;
pub mod geometry;
pub mod illum;
pub mod lens;
pub mod mesh;
pub mod moments;
pub mod outputs;
pub mod people;
pub mod projector;
/// The former capsule mannequin's module path, kept for its callers: people
/// are now the rigged humans of `people`.
pub use people as mannequin;
pub mod render;
pub mod rig;
pub mod scene;
pub mod sensor;
pub mod sources;
pub mod stream;

use camera::Fisheye;
use geometry::V3;
use scene::Scene;
use vigil_contract::{Layout, Recording, RobotSpec, SensorKind, SensorSpec, WorldFrame};

/// What a scene is built from: the apartment's layout and the robot's body.
/// (The furniture and room meshes come from the process-wide scene library,
/// not from here; a recording supplies both fields via `of`.)
#[derive(Clone, Copy, Debug)]
pub struct SceneSource<'a> {
    pub layout: &'a Layout,
    pub robot: &'a RobotSpec,
}

impl<'a> SceneSource<'a> {
    pub fn new(layout: &'a Layout, robot: &'a RobotSpec) -> Self {
        SceneSource { layout, robot }
    }

    /// The scene source of a recording: its layout and robot.
    pub fn of(rec: &'a Recording) -> Self {
        SceneSource { layout: &rec.layout, robot: &rec.robot }
    }
}

/// The ceiling camera among `sensors`, or an error naming what is missing.
pub fn ceiling_camera_spec(sensors: &[SensorSpec]) -> Result<&SensorSpec, String> {
    sensors
        .iter()
        .find(|s| s.kind == SensorKind::CeilingCamera)
        .ok_or_else(|| "no CeilingCamera sensor".to_string())
}

/// The ceiling camera at the given resolution, from the sensor's mount, axis
/// and horizontal FOV.
pub fn ceiling_camera(spec: &SensorSpec, width: u32, height: u32) -> Fisheye {
    Fisheye::matching_hfov(
        width,
        height,
        spec.fov_deg[0] as f64,
        V3::from_f32(spec.mount),
        V3::from_f32(spec.axis),
    )
}

/// The parts of the scene that never move: room shell and fixed furniture.
pub fn static_scene(src: &SceneSource) -> Scene {
    let mut s = Scene::shell(src.layout);
    s.objects.extend(
        src.layout
            .furniture
            .iter()
            .filter(|f| !f.movable)
            .map(|f| furniture::furniture(f, f.position, f.yaw_rad)),
    );
    s
}

/// The full scene of one frame: `fixed` plus movable furniture at its frame
/// pose (layout pose if the frame does not list it), each door leaf the
/// frame lists at its angle, the robot and people.
pub fn frame_scene(src: &SceneSource, fixed: &Scene, frame: &WorldFrame) -> Scene {
    frame_scene_with(src, fixed, frame, people::Bvh::Refit)
}

/// `frame_scene` with an explicit BVH strategy for the people
/// (`vigil_scene_bench` compares them; the hits are the same).
pub fn frame_scene_with(src: &SceneSource, fixed: &Scene, frame: &WorldFrame, bvh: people::Bvh) -> Scene {
    let mut s = fixed.clone();
    for f in src.layout.furniture.iter().filter(|f| f.movable) {
        let (pos, yaw) = frame
            .objects
            .iter()
            .find(|o| o.id == f.id)
            .map_or((f.position, f.yaw_rad), |o| (o.position, o.yaw_rad));
        s.objects.push(furniture::furniture(f, pos, yaw));
    }
    // A door leaf only where the frame gives its angle: a frame without
    // doors (every recording before leaves) draws the openings as gaps.
    s.objects.extend(
        frame
            .doors
            .iter()
            .filter_map(|d| vigil_contract::door::leaf_box(src.layout, &d.id, d.open_rad))
            .map(|b| scene::door_leaf(&b)),
    );
    s.objects.push(scene::robot(src.robot, &frame.robot));
    s.objects
        .extend(frame.people.iter().map(|p| people::person_with(p, bvh)));
    s
}

/// The recorded frame nearest to `t`, s.
pub fn frame_at(rec: &Recording, t: f64) -> Option<(usize, &WorldFrame)> {
    rec.frames.iter().enumerate().min_by(|a, b| {
        (a.1.t as f64 - t)
            .abs()
            .total_cmp(&(b.1.t as f64 - t).abs())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry::{Ray, Shape};
    use scene::{Class, Material};
    use vigil_contract::door::{leaf_box, DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
    use vigil_contract::*;

    /// vigil-contract's door fixture (`door::two_rooms`, the `fixtures`
    /// feature), its leaf on the north jamb swinging into the west room.
    fn layout() -> Layout {
        vigil_contract::door::two_rooms(HingeEnd::End)
    }

    fn robot_spec() -> RobotSpec {
        RobotSpec {
            name: "t".into(),
            base_diameter_m: 0.46,
            base_height_m: 0.34,
            neck_min_m: 0.3,
            neck_max_m: 1.0,
            head_diameter_m: 0.18,
            head_height_m: 0.18,
            wheel_diameter_m: 0.1,
            max_speed_room_m_s: 0.5,
            max_speed_corridor_m_s: 0.8,
            mass_kg: 10.0,
            compute: vec![],
        }
    }

    /// The robot in the west room's far corner, nobody else, the given doors.
    fn frame(doors: Vec<DoorFrame>) -> WorldFrame {
        WorldFrame {
            t: 0.0,
            people: vec![],
            robot: RobotState {
                position: [0.3, 2.7],
                yaw_rad: 0.0,
                linear_speed_m_s: 0.0,
                neck_m: 0.5,
                head_pitch_rad: 0.0,
                mode: RobotMode::Docked,
                light: LightMode::Off,
                path: vec![],
                battery_pct: 90.0,
                towing: None,
                shutter_open: false,
                lidar: vec![],
            },
            objects: vec![],
            room_light: 0.0,
            doors,
        }
    }

    /// A frame draws a door's leaf only when it lists the door, as the one
    /// box `leaf_box` gives at its angle: closed, a ray through the doorway
    /// meets it on the west face (x 1.95) with the leaf's reflectance; open
    /// square into the west room, that ray passes and one along the wall
    /// meets the leaf on the north jamb's line. A frame without doors, or
    /// one naming an opening without a leaf, draws none. The leaf is the
    /// scene manifest's door material, with the manifest's NIR albedo.
    #[test]
    fn a_frame_draws_a_door_leaf_only_where_it_lists_the_door() {
        let (lay, spec) = (layout(), robot_spec());
        let src = SceneSource::new(&lay, &spec);
        let fixed = static_scene(&src);
        let wood = &vigil_scene::Scene::shared().manifest.materials[vigil_contract::door::DOOR_LEAF_MATERIAL];
        let is_leaf = |m: &Material| matches!(m, Material::Scene { id, rho, .. } if *id == vigil_contract::door::DOOR_LEAF_MATERIAL && *rho == wood.nir850.value);
        let leaves = |s: &Scene| s.objects.iter().filter(|o| o.class == Class::Wall && o.prims.iter().any(|p| is_leaf(&p.material))).count();
        let through = Ray { o: V3::new(1.0, 1.4, 1.0), d: V3::new(1.0, 0.0, 0.0) };
        let along = Ray { o: V3::new(1.55, 0.5, 1.0), d: V3::new(0.0, 1.0, 0.0) };
        let without = frame_scene(&src, &fixed, &frame(vec![]));
        assert_eq!(leaves(&without), 0);
        assert!(without.intersect(&through, 100.0).is_none(), "the doorway is a gap");
        assert!(without.intersect(&along, 100.0).is_none());
        let unknown = frame_scene(&src, &fixed, &frame(vec![DoorFrame { id: "nowhere".into(), open_rad: 0.0 }]));
        assert_eq!(unknown.objects.len(), without.objects.len(), "no leaf for an opening the layout lacks");
        for a in [DOOR_CLOSED_RAD, DOOR_OPEN_RAD] {
            let s = frame_scene(&src, &fixed, &frame(vec![DoorFrame { id: "d".into(), open_rad: a }]));
            assert_eq!((s.objects.len(), leaves(&s)), (without.objects.len() + 1, 1), "{a} rad");
            let b = leaf_box(&lay, "d", a).unwrap();
            let leaf = s.objects.iter().find(|o| o.prims.iter().any(|p| is_leaf(&p.material))).unwrap();
            let Shape::Box { c, half, yaw } = leaf.prims[0].shape.clone() else { panic!("the leaf is a box") };
            assert!((c - V3::new(b.centre[0] as f64, b.centre[1] as f64, 1.0)).norm() < 1e-6, "{a} rad: {c:?} vs {b:?}");
            assert!((half - V3::new(0.4, 0.02, 1.0)).norm() < 1e-6, "{half:?}");
            assert!((yaw - b.yaw_rad as f64).abs() < 1e-9);
            let (h_through, h_along) = (s.intersect(&through, 100.0), s.intersect(&along, 100.0));
            if a == DOOR_CLOSED_RAD {
                let h = h_through.expect("closed, the doorway is shut");
                assert!((h.t - 0.95).abs() < 1e-5 && h.class == Class::Wall, "{h:?}");
                assert_eq!(h.rho, wood.nir850.value, "the manifest's door wood");
                assert!(wood.nir850.source.is_some(), "door_wood's NIR albedo is from a measured spectrum");
                assert!(h_along.is_none(), "closed, nothing in the west room");
            } else {
                assert!(h_through.is_none(), "open, the doorway is clear");
                let h = h_along.expect("open, the leaf stands in the west room");
                assert!((h.t - (1.76 - 0.5)).abs() < 1e-5, "{h:?}");
            }
        }
    }
}

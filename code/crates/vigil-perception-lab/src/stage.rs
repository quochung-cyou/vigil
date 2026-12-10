//! The lab's world: the World's own apartment (vigil-world
//! `apartment::build`: its layout and places, the robot and the sensors as
//! the World has them), ready for sampling scenes and capturing them with
//! the room node's camera. A recorded night's frames are used only through
//! `night_layout`, which refuses a night recorded in another layout.

use crate::labels::{labels_with, Labels};
use crate::sampler::{Sample, Stage};
use std::path::Path;
use vigil_contract::{Layout, Recording, RobotSpec, SensorSpec};
use vigil_world::camera_node::{Capture, CeilingCamera};

/// The room the ceiling camera watches.
pub const CAMERA_ROOM: &str = "bedroom";

/// A recorded night's layout, for windows taken from recorded nights: the
/// recording's own, refused unless it is the World's (`apartment::build`),
/// every item, wall, opening, room and zone that differs named
/// (`layout_differences`).
pub fn night_layout(rec: &Recording) -> Result<&Layout, String> {
    let differs = layout_differences(&rec.layout, &vigil_world::apartment::build().layout);
    if differs.is_empty() {
        Ok(&rec.layout)
    } else {
        Err(format!("the night was recorded in another layout than the World's: {}", differs.join("; ")))
    }
}

/// What differs between a recorded layout and the World's, by id: each
/// item, wall, opening, room and zone that only one has, or that both have
/// but not alike (an item with where each has it).
pub fn layout_differences(recorded: &Layout, world: &Layout) -> Vec<String> {
    fn by_id<T: PartialEq>(what: &str, rec: &[T], world: &[T], id: impl Fn(&T) -> &str, show: impl Fn(&T) -> String, out: &mut Vec<String>) {
        for r in rec {
            match world.iter().find(|w| id(w) == id(r)) {
                None => out.push(format!("{what} {} only in the recording", id(r))),
                Some(w) if w != r => out.push(format!("{what} {} recorded {}, the World's {}", id(r), show(r), show(w))),
                Some(_) => {}
            }
        }
        for w in world.iter().filter(|w| !rec.iter().any(|r| id(r) == id(w))) {
            out.push(format!("{what} {} only in the World's", id(w)));
        }
    }
    let mut out = Vec::new();
    if recorded.ceiling_height_m != world.ceiling_height_m {
        out.push(format!("the ceiling recorded at {} m, the World's at {} m", recorded.ceiling_height_m, world.ceiling_height_m));
    }
    let item = |f: &vigil_contract::Furniture| format!("at ({:.3}, {:.3}) {:.3} rad, {:?} m", f.position[0], f.position[1], f.yaw_rad, f.size_m);
    by_id("item", &recorded.furniture, &world.furniture, |f| &f.id, item, &mut out);
    let wall = |w: &vigil_contract::Wall| format!("{:?}–{:?}", w.a, w.b);
    by_id("wall", &recorded.walls, &world.walls, |w| &w.id, wall, &mut out);
    let opening = |o: &vigil_contract::Opening| format!("on {} at {:.3} m, {:.3} m wide{}", o.wall_id, o.offset_m, o.width_m, if o.leaf.is_some() { ", with a leaf" } else { "" });
    by_id("opening", &recorded.openings, &world.openings, |o| &o.id, opening, &mut out);
    by_id("room", &recorded.rooms, &world.rooms, |r| &r.id, |r| format!("{:?}", r.polygon), &mut out);
    by_id("zone", &recorded.zones, &world.zones, |z| &z.id, |z| format!("{:?}", z.polygon), &mut out);
    out
}

pub struct Lab {
    /// The World's apartment layout (`apartment::build`), the one it renders.
    pub layout: Layout,
    /// The robot (`devices::robot_spec`) and the sensors, the ceiling radar
    /// at its commissioned mount (`devices::sensors`), as the World has them.
    pub robot: RobotSpec,
    pub sensors: Vec<SensorSpec>,
    pub stage: Stage,
    /// Label segmentation with v2's eight classes (labels::seg_class_v2).
    pub v2_classes: bool,
}

impl Lab {
    /// The lab of the World's apartment, its robot at rest on its dock
    /// (`world::robot_at_rest`), as a World starts.
    pub fn world() -> Result<Self, String> {
        let apt = vigil_world::apartment::build();
        let mount = vigil_world::radar_link::commissioned_ceiling_radar(&apt.layout).ok_or("the apartment's layout has no bed to install the ceiling radar over")?;
        let docked = vigil_world::world::robot_at_rest(apt.places.robot_dock);
        let stage = Stage::new(apt.layout.clone(), apt.places, CAMERA_ROOM, docked)?;
        Ok(Lab { layout: apt.layout, robot: vigil_world::devices::robot_spec(), sensors: vigil_world::devices::sensors(&mount), stage, v2_classes: false })
    }

    /// The product's perceiver for this lab's apartment: the model behind the
    /// room node's ceiling camera (its calibration), the room's context and
    /// exits, at vigil-perception's defaults. The scorers' one constructor.
    pub fn perceiver(&self, model_path: &Path) -> Result<vigil_perception::Perceiver, String> {
        self.perceiver_with(model_path, vigil_perception::PerceptionConfig::default())
    }

    /// The same perceiver with configuration `cfg` (a comparison's arm).
    pub fn perceiver_with(&self, model_path: &Path, cfg: vigil_perception::PerceptionConfig) -> Result<vigil_perception::Perceiver, String> {
        let cam = self.camera(0, Default::default())?;
        let room = vigil_perception::RoomContext::from_layout(
            &self.layout,
            self.stage.places.standing_at_bed,
            self.stage.places.mattress_m,
        );
        let (model, info) = (vigil_perception::Model::load(model_path)?, vigil_perception::ModelInfo::for_model(model_path)?);
        let mut p = vigil_perception::Perceiver::with_config(model, info, cam.calibration(), room, cfg);
        p.set_exits(vigil_perception::room_exits(&self.layout, self.stage.places.standing_at_bed));
        Ok(p)
    }

    /// The room node's ceiling camera in this lab's apartment, its noise
    /// seeded `seed` and its installation varied by `var`.
    pub fn camera(&self, seed: u64, var: vigil_world::camera_node::Variation) -> Result<CeilingCamera, String> {
        CeilingCamera::new(&self.layout, &self.robot, &self.sensors, seed, var)
    }

    /// Capture a sample with its own installation variation and noise seed.
    pub fn capture(
        &self,
        sample: &Sample,
        seed: u64,
        index: u32,
    ) -> Result<(Capture, Labels), String> {
        self.capture_installed(sample, None, seed, index)
    }

    /// `capture`, or with `spread` by a unit of the real-video plan's
    /// installation spread (vigil-world `CeilingCamera::installed`: the room
    /// built to its ceiling, its attitude and lens, the sample's LED and
    /// moon). The labels come from the camera drawn, as always.
    pub fn capture_installed(
        &self,
        sample: &Sample,
        spread: Option<&vigil_world::camera_node::Spread>,
        seed: u64,
        index: u32,
    ) -> Result<(Capture, Labels), String> {
        let cam = CeilingCamera::installed(&self.layout, &self.robot, &self.sensors, seed, sample.variation, spread)?;
        let cap = cam.capture_with(&sample.layout, &sample.frame, index);
        let people: Vec<_> = sample
            .frame
            .people
            .iter()
            .cloned()
            .zip(sample.postures.iter().copied())
            .collect();
        let lab = labels_with(
            &cap.image,
            cam.fisheye(),
            &people,
            self.v2_classes.then_some(&sample.layout),
        );
        Ok((cap, lab))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lab's apartment is the World's: its layout and places
    /// (`apartment::build`), its robot at rest on the World's dock.
    #[test]
    fn the_lab_is_the_worlds_apartment() {
        let lab = Lab::world().unwrap();
        let apt = vigil_world::apartment::build();
        assert_eq!(lab.layout, apt.layout);
        assert_eq!(lab.stage.places.robot_dock, apt.places.robot_dock);
        assert_eq!(lab.stage.robot, vigil_world::world::robot_at_rest(apt.places.robot_dock));
        assert!(lab.sensors.iter().any(|s| s.kind == vigil_contract::SensorKind::CeilingCamera));
    }

    /// A night recorded in the World's layout is used; one recorded in
    /// another is refused, naming each item, wall and opening that differs.
    #[test]
    fn a_night_in_another_layout_is_refused_naming_what_differs() {
        let world = vigil_world::apartment::build().layout;
        assert_eq!(layout_differences(&world, &world), Vec::<String>::new());
        let mut other = world.clone();
        other.furniture.iter_mut().find(|f| f.id == "wardrobe").unwrap().position = [3.3, 3.72];
        other.walls.retain(|w| w.id != "w-west");
        other.openings.iter_mut().find(|o| o.leaf.is_some()).unwrap().leaf = None;
        let d = layout_differences(&other, &world);
        assert_eq!(d.len(), 3, "{d:#?}");
        assert!(d[0].starts_with("item wardrobe recorded at (3.300, 3.720)"), "{}", d[0]);
        assert!(d.iter().any(|s| s == "wall w-west only in the World's"), "{d:?}");
        assert!(d.iter().any(|s| s.starts_with("opening ") && s.contains("the World's") && s.ends_with("with a leaf")), "{d:?}");
    }

    /// The stored apartment night is used exactly when it was recorded in the
    /// World's layout. Otherwise it is refused, naming exactly what differs,
    /// checked against a diff of the two layouts made here, field by field
    /// (not through `night_layout`). This holds before and after the night
    /// is recorded again: today (recorded before the en-suite layout B) it
    /// takes the refusal, after phase C's re-record the use. It prints which.
    #[test]
    fn the_stored_apartment_night_is_used_only_in_the_worlds_layout() {
        use std::collections::BTreeSet;
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").join(vigil_contract::fixtures::APARTMENT_NIGHT);
        let rec = vigil_contract::fixtures::read_recording(&path).unwrap();
        let world = vigil_world::apartment::build().layout;
        // What differs, as (kind, id): every id either layout has whose
        // entries are not equal (missing on one side counts).
        fn differing<T: PartialEq>(kind: &str, a: &[T], b: &[T], id: impl Fn(&T) -> String, out: &mut BTreeSet<(String, String)>) {
            let ids: BTreeSet<String> = a.iter().chain(b).map(&id).collect();
            for i in ids {
                let (x, y) = (a.iter().find(|t| id(t) == i), b.iter().find(|t| id(t) == i));
                if x != y {
                    out.insert((kind.to_string(), i));
                }
            }
        }
        let (r, w) = (&rec.layout, &world);
        let mut expected = BTreeSet::new();
        if r.ceiling_height_m != w.ceiling_height_m {
            expected.insert(("the".to_string(), "ceiling".to_string()));
        }
        differing("item", &r.furniture, &w.furniture, |f| f.id.clone(), &mut expected);
        differing("wall", &r.walls, &w.walls, |x| x.id.clone(), &mut expected);
        differing("opening", &r.openings, &w.openings, |o| o.id.clone(), &mut expected);
        differing("room", &r.rooms, &w.rooms, |x| x.id.clone(), &mut expected);
        differing("zone", &r.zones, &w.zones, |z| z.id.clone(), &mut expected);
        match night_layout(&rec) {
            Ok(l) => {
                println!("the stored apartment night is in the World's layout: used");
                assert_eq!(expected, BTreeSet::new());
                assert_eq!(l, &world);
            }
            Err(e) => {
                println!("the stored apartment night is refused: {e}");
                let named: BTreeSet<(String, String)> = e
                    .split_once(": ")
                    .map(|(_, list)| list.split("; ").filter_map(|d| d.split(' ').next().zip(d.split(' ').nth(1))).map(|(k, i)| (k.to_string(), i.to_string())).collect())
                    .unwrap_or_default();
                assert!(!expected.is_empty(), "refused with nothing differing: {e}");
                assert_eq!(named, expected, "{e}");
            }
        }
    }
}

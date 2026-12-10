//! The true site of a mapping run (simulation only): the building's
//! authored layout, the apartment being onboarded, where its robot docks,
//! and everything the scorer compares the robot's map with.
//!
//! - `night`: vigil-world's care apartment on its own (the Twin's night).
//! - `wing-N`: apartment N of the care-home wing (vigil-wing), mapped inside
//!   the whole building, so its LiDAR meets the real neighbouring walls.
//!
//! Onboarding procedure [D]: every door out of the apartment is closed (its
//! entry door and its latched patio door: their leaves, the layout's, in
//! their openings), interior doors stay open, nobody is inside.

use vigil_contract::door::DOOR_CLOSED_RAD;
use vigil_contract::*;
use vigil_mapping::Se2;
use vigil_nav::Grid;
use vigil_sim::lidar::Obstacle;
use vigil_world::lidar_scene::LidarScene;

/// Robot base radius, metres (vigil-world robot_spec: Ø 0.46 m).
pub const BASE_RADIUS_M: f32 = 0.23;
/// Cell size of the truth rasters, metres (the robot's map uses the same).
pub const TRUTH_RES_M: f32 = 0.04;

#[derive(Clone, Debug)]
pub struct Site {
    pub name: String,
    /// The building (world frame).
    pub layout: Layout,
    /// Id prefix of the apartment's elements in `layout` ("" or "apt-3/").
    pub prefix: String,
    /// The robot on its dock, world frame: the map frame's origin.
    pub dock: Se2,
    /// The apartment's entry opening (closed for the scan).
    pub entry_id: String,
    /// The bed's standing point and other named places, world frame.
    pub places: vigil_world::apartment::Places,
    /// Where the apartment sits in the world: world = placement · apartment.
    /// The apartment's own frame is the one its product (room node, robot,
    /// care plan) and its recordings use; identity for the night apartment.
    pub placement: vigil_wing::placement::Placement,
}

impl Site {
    /// A world point in the apartment's frame.
    pub fn to_apartment(&self, p: [f32; 2]) -> [f32; 2] {
        self.placement.to_local(p)
    }

    /// The dock in the apartment's frame (the true map → apartment transform).
    pub fn dock_in_apartment(&self) -> Se2 {
        let p = self.placement.to_local([self.dock.x as f32, self.dock.y as f32]);
        Se2::new(p[0] as f64, p[1] as f64, vigil_mapping::geom::wrap(self.dock.th - self.placement.yaw as f64))
    }
}

pub fn site_names() -> Vec<String> {
    let mut v = vec!["night".to_string()];
    for k in 1..=2 * vigil_wing::layout::PER_SIDE {
        v.push(format!("wing-{k}"));
    }
    v
}

impl Site {
    pub fn by_name(name: &str) -> Result<Site, String> {
        if name == "night" {
            let apt = vigil_world::apartment::build();
            let d = apt.places.robot_dock;
            return Ok(Site {
                name: name.into(),
                layout: apt.layout,
                prefix: String::new(),
                dock: Se2::new(d.x as f64, d.y as f64, d.yaw as f64),
                entry_id: "door-entry".into(),
                places: apt.places,
                placement: vigil_wing::placement::Placement::identity(),
            });
        }
        let n: usize = name
            .strip_prefix("wing-")
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| format!("unknown site {name:?}; try one of {:?}", site_names()))?;
        let wing = vigil_wing::layout::build();
        let slot = wing
            .slots
            .iter()
            .find(|s| s.number as usize == n)
            .ok_or_else(|| format!("the wing has no apartment {n}"))?;
        let d = slot.places.robot_dock;
        Ok(Site {
            name: name.into(),
            layout: wing.layout.clone(),
            prefix: format!("{}/", slot.id),
            dock: Se2::new(d.x as f64, d.y as f64, d.yaw as f64),
            entry_id: format!("{}/door-entry", slot.id),
            places: slot.places,
            placement: slot.placement,
        })
    }

    /// The same site with the apartment's furniture replaced (ids keep the prefix).
    pub fn with_furniture(mut self, furniture: Vec<Furniture>) -> Site {
        let prefix = self.prefix.clone();
        self.layout.furniture.retain(|f| !f.id.starts_with(&prefix));
        self.layout.furniture.extend(furniture);
        self
    }

    pub fn mine<'a>(&'a self, id: &'a str) -> bool {
        id.starts_with(&self.prefix)
    }

    pub fn walls(&self) -> Vec<&Wall> {
        self.layout.walls.iter().filter(|w| self.mine(&w.id)).collect()
    }

    pub fn furniture(&self) -> Vec<&Furniture> {
        self.layout.furniture.iter().filter(|f| self.mine(&f.id)).collect()
    }

    pub fn zones(&self) -> Vec<&Zone> {
        self.layout.zones.iter().filter(|z| self.mine(&z.id)).collect()
    }

    pub fn rooms(&self) -> Vec<&Room> {
        self.layout.rooms.iter().filter(|r| self.mine(&r.id)).collect()
    }

    /// Doors of the apartment as (opening, centre, wall direction), world frame.
    pub fn doors(&self) -> Vec<(Opening, [f32; 2], [f32; 2])> {
        self.layout
            .openings
            .iter()
            .filter(|o| o.kind == OpeningKind::Door && self.mine(&o.id))
            .filter_map(|o| {
                let w = self.layout.walls.iter().find(|w| w.id == o.wall_id)?;
                let len = ((w.b[0] - w.a[0]).powi(2) + (w.b[1] - w.a[1]).powi(2)).sqrt();
                let dir = [(w.b[0] - w.a[0]) / len, (w.b[1] - w.a[1]) / len];
                let s = o.offset_m + o.width_m / 2.0;
                Some((o.clone(), [w.a[0] + dir[0] * s, w.a[1] + dir[1] * s], dir))
            })
            .collect()
    }

    /// The apartment's doors out, closed for the scan: its entry door and
    /// every latched door of it (the patio door), at 0 (`WorldFrame::doors`).
    pub fn closed_doors(&self) -> Vec<DoorFrame> {
        self.layout
            .openings
            .iter()
            .filter(|o| self.mine(&o.id) && o.leaf.is_some() && (o.id == self.entry_id || !vigil_contract::door::passable(o)))
            .map(|o| DoorFrame { id: o.id.clone(), open_rad: DOOR_CLOSED_RAD })
            .collect()
    }

    /// Everything the LiDAR can hit: the building, the walker where it
    /// stands, and the closed doors out (`closed_doors`).
    pub fn lidar_obstacles(&self) -> Vec<Obstacle> {
        let scene = LidarScene::new(&self.layout);
        let objects: Vec<ObjectFrame> = self
            .layout
            .furniture
            .iter()
            .filter(|f| f.kind == FurnitureKind::Walker)
            .map(|f| ObjectFrame {
                id: f.id.clone(),
                position: f.position,
                yaw_rad: f.yaw_rad,
                moved_by: None,
            })
            .collect();
        scene.obstacles_with_doors(&[], &objects, &self.closed_doors())
    }

    /// Bounds of the apartment's walls, world frame, with a margin.
    pub fn bounds(&self, margin: f32) -> ([f32; 2], [f32; 2]) {
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for w in self.walls() {
            for p in [w.a, w.b] {
                lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                hi = [hi[0].max(p[0]), hi[1].max(p[1])];
            }
        }
        ([lo[0] - margin, lo[1] - margin], [hi[0] + margin, hi[1] + margin])
    }

    /// What stands in the LiDAR's plane and in the robot's way: walls (the
    /// doorways people pass cut out, but the entry door's, closed; a latched
    /// door's is never cut), furniture except the dock plate (the robot
    /// drives onto it), the walker. Over the whole building.
    pub fn obstacle_grid(&self, res: f32) -> Grid {
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for w in &self.layout.walls {
            for p in [w.a, w.b] {
                lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                hi = [hi[0].max(p[0]), hi[1].max(p[1])];
            }
        }
        let mut g = Grid::new([lo[0] - 0.5, lo[1] - 0.5], [hi[0] + 0.5, hi[1] + 0.5], res);
        for w in &self.layout.walls {
            let len = ((w.b[0] - w.a[0]).powi(2) + (w.b[1] - w.a[1]).powi(2)).sqrt();
            let dir = [(w.b[0] - w.a[0]) / len, (w.b[1] - w.a[1]) / len];
            let mut cuts: Vec<(f32, f32)> = self
                .layout
                .openings
                .iter()
                .filter(|o| o.wall_id == w.id && vigil_contract::door::passable(o) && o.id != self.entry_id)
                .map(|o| (o.offset_m, o.offset_m + o.width_m))
                .collect();
            cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut s = 0.0;
            for (c0, c1) in cuts.into_iter().chain([(len, len)]) {
                if c0 > s {
                    let a = [w.a[0] + dir[0] * s, w.a[1] + dir[1] * s];
                    let b = [w.a[0] + dir[0] * c0, w.a[1] + dir[1] * c0];
                    g.fill_segment(a, b, w.thickness_m);
                }
                s = c1;
            }
        }
        for f in &self.layout.furniture {
            if f.kind == FurnitureKind::RobotDock {
                continue;
            }
            g.fill_box(f.position, [f.size_m[0], f.size_m[1]], f.yaw_rad);
        }
        g
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_site_builds_and_its_dock_is_free() {
        for name in site_names() {
            let s = Site::by_name(&name).unwrap();
            let g = s.obstacle_grid(TRUTH_RES_M).inflated(BASE_RADIUS_M);
            assert!(g.free_at([s.dock.x as f32, s.dock.y as f32]), "{name}: dock blocked");
            assert!(s.closed_doors().iter().any(|d| d.id == s.entry_id), "{name}: no entry door closed for the scan");
            assert_eq!(s.furniture().len(), 14, "{name}");
            // The bedroom's door to the living room, the en-suite's, the entry and the patio door.
            assert_eq!(s.doors().len(), 4, "{name}");
            let closed: Vec<String> = s.closed_doors().into_iter().map(|d| d.id).collect();
            assert_eq!(closed, [format!("{}door-entry", s.prefix), format!("{}door-patio", s.prefix)], "{name}: the doors out closed");
        }
    }
}

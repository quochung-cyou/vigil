//! One apartment of the home: the apartment engine (`vigil_world::World`:
//! its devices and the product behind its bus) and where it sits in the
//! wing. The home's people move in wing coordinates; every step they are
//! handed to the apartment in its own frame (`now`), with its bathroom
//! door's and entry door's angles (door.rs), and the apartment's robot and walking aid come
//! back out in wing coordinates for the wing's frames.

use crate::door::{BathDoor, PassDoor};
use crate::layout::Wing;
use crate::placement::Placement;
use crate::plan::NightPlan;
use crate::posture::{resident_frame, staff_frame};
use crate::aid::Hands;
use crate::resident::WingResident;
use crate::staff::StaffTeam;
use vigil_contract::{ResidentInfo, WingObject, WingRobot};
use vigil_nodes::bus::ProductBus;
use vigil_world::{AidMove, AptNow, AptSetup, ResidentNow, World, WorldConfig};

/// The installation of apartment `slot` for tonight's resident. The walking
/// aid starts at `walker_start` (apartment frame) if given (sim.rs gives a
/// walker user's own place for the night, #79), else left by the armchair
/// (out of reach) or at the bedside as the plan says, heading 0.
pub fn setup(slot: usize, wing: &Wing, plan: &NightPlan, walker_start: Option<vigil_nav::Pose2>, seed: u64) -> AptSetup {
    let s = &wing.slots[slot];
    let local = wing.apartment.places;
    AptSetup {
        number: s.number,
        id: s.id.clone(),
        resident: ResidentInfo {
            room: format!("{}/bedroom", s.id),
            ..plan.profile.info()
        },
        // The resident's and the home's commissioned values (the demo home's file).
        thresholds: plan.thresholds.clone(),
        dispatch: vigil_world::demo_home::home().dispatch_policy.clone(),
        emergency_video: plan.emergency_video,
        walker_start: walker_start.unwrap_or_else(|| {
            let [x, y] = if plan.aid_out_of_reach { local.walker_start } else { local.aid_bedside };
            vigil_nav::Pose2 { x, y, yaw: 0.0 }
        }),
        seed,
        // The wing's frame is the site's: the apartment's placement in it (R1).
        site_from_apartment: s.placement,
    }
}

pub struct Apt {
    pub slot: usize,
    pub id: String,
    pub placement: Placement,
    pub world: World,
    /// Its en-suite bathroom door (door.rs), in every frame of the apartment.
    pub bath_door: BathDoor,
    /// Its entry door, a fire door with a closer (door.rs `PassDoor`), in
    /// every frame of the apartment: people passing open it.
    pub entry_door: PassDoor,
}

impl Apt {
    /// Apartment `slot` with its product on `bus`.
    pub fn new(
        slot: usize,
        wing: &Wing,
        plan: &NightPlan,
        walker_start: Option<vigil_nav::Pose2>,
        cfg: &WorldConfig,
        seed: u64,
        bus: Box<dyn ProductBus + Send>,
    ) -> Self {
        let s = &wing.slots[slot];
        Apt {
            slot,
            id: s.id.clone(),
            placement: s.placement,
            world: World::with_bus(cfg, setup(slot, wing, plan, walker_start, seed), bus),
            bath_door: BathDoor::new(),
            // A self-closer or a free-swing closer: its rest has no clock.
            entry_door: PassDoor::new(&wing.layout, &format!("{}/{}", s.id, vigil_world::apartment::ENTRY_DOOR_ID), vigil_world::apartment::ENTRY_DOOR_ID, 0.0),
        }
    }

    /// The walking aid where it truly is, in wing coordinates, as the
    /// residents and carers see it. (Until the walker errand's descope,
    /// 2026-11-15, None while the robot had it on its hitch; the World no
    /// longer couples, so it is always there to take.)
    pub fn walker_seen(&self) -> Option<vigil_nav::Pose2> {
        Some(self.placement.pose_to_wing(self.world.walker_pose()))
    }

    /// Who is in this apartment now, in its frame, and its own resident.
    pub fn now<'a>(
        &self,
        wing: &Wing,
        residents: &'a [WingResident],
        team: &StaffTeam,
    ) -> AptNow<'a> {
        let pl = &self.placement;
        let here = |p: [f32; 2]| wing.slot_at(p) == Some(self.slot);
        let mut people: Vec<_> = residents
            .iter()
            .filter(|r| here(r.pos))
            .map(|r| pl.person_to_local(resident_frame(r)))
            .collect();
        people.extend(
            team.members
                .iter()
                .filter(|m| here(m.pos))
                .map(|m| pl.person_to_local(staff_frame(m))),
        );
        let r = &residents[self.slot];
        AptNow {
            people,
            resident: ResidentNow {
                inside: here(r.pos),
                pos: pl.to_local(r.pos),
                yaw: pl.yaw_to_local(r.yaw),
                state: r.state,
                // A carer carrying it (staff.rs), else the resident's hands (#79).
                aid: match team.carrying(self.slot) {
                    Some((carer, grip)) => AidMove::Carer { carer: pl.to_local(carer), grip: pl.pose_to_local(grip) },
                    None => match r.hands {
                        Hands::Off => AidMove::Rest,
                        Hands::Grip => AidMove::Grip,
                        Hands::Slide(to) => AidMove::Hand { to: pl.pose_to_local(to), speed_m_s: crate::aid::SEATED_SLIDE_M_S },
                    },
                },
                walk_speed_m_s: r.walk_speed_m_s(),
                on_floor: r.on_floor(),
                torso: pl.torso_to_local(&r.torso),
                breathing: &r.breathing,
            },
            doors: vec![self.bath_door.frame(), self.entry_door.frame()],
        }
    }

    /// The robot for the wing's frames, in wing coordinates.
    pub fn robot_frame(&self) -> WingRobot {
        let s = self.world.robot_now();
        let p = self.placement.pose_to_wing(self.world.robot_pose());
        WingRobot {
            id: self.world.setup().robot_id(),
            apartment_id: self.id.clone(),
            position: [p.x, p.y],
            yaw_rad: p.yaw,
            linear_speed_m_s: s.linear_speed_m_s,
            neck_m: s.neck_m,
            mode: s.mode,
            light: s.light,
            towing: s.towing.is_some(),
            battery_pct: s.battery_pct,
        }
    }

    /// The apartment's door leaves for the wing's frames: the angles in this
    /// apartment's own frames (the bathroom and entry doors, and every other
    /// leaf with a rest angle at it, as its World adds them:
    /// `vigil_world::world::doors_at_rest`, the latched patio door closed;
    /// `night`, the home's night programme, for any hold-open leaf),
    /// under the wing layout's ids for the openings (layout.rs
    /// `place_layout`: `apt-N/door-bath`, `apt-N/door-entry`, `apt-N/door-patio`).
    pub fn wing_door_frames(&self, night: bool) -> Vec<vigil_contract::DoorFrame> {
        let own = vigil_world::world::doors_at_rest(&self.world.apartment().layout, &[self.bath_door.frame(), self.entry_door.frame()], night);
        own.into_iter().map(|d| vigil_contract::DoorFrame { id: format!("{}/{}", self.id, d.id), ..d }).collect()
    }

    /// The walking aid for the wing's frames, in wing coordinates.
    pub fn walker_frame(&self) -> WingObject {
        let (pos, yaw) = self.world.walker();
        WingObject {
            id: format!("walker-{}", self.slot + 1),
            apartment_id: self.id.clone(),
            position: self.placement.to_wing(pos),
            yaw_rad: self.placement.yaw_to_wing(yaw),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout;
    use crate::plan::{tonight, NightPlan};

    /// Every apartment's room node, scripted night or routine night, is
    /// provisioned from the demo home's file through the product's mapping,
    /// with its confirmed map's exit zones: the plan `World::with_bus` sends
    /// (`world::care_plan` on the apartment's commissioning message) is the
    /// product function's on the file's values for that resident and those
    /// zones. The simulator builds no plan of its own.
    #[test]
    fn every_room_node_is_provisioned_from_the_demo_home_s_file() {
        let wing = layout::build();
        let home = vigil_world::demo_home::home();
        let cfg = vigil_world::WorldConfig::default();
        let routine: Vec<NightPlan> = vigil_day::residents::roster().into_iter().map(NightPlan::routine).collect();
        for plans in [tonight(), routine] {
            for (slot, plan) in plans.iter().enumerate() {
                let s = setup(slot, &wing, plan, None, 1);
                let id = plan.profile.id();
                assert_eq!(&s.thresholds, home.thresholds(&id).unwrap(), "{id}");
                assert_eq!(s.dispatch, home.dispatch_policy, "{id}");
                assert_eq!(s.site_from_apartment, wing.slots[slot].placement, "{id}: the apartment's placement");
                let msg = vigil_nodes::msg::CommissionedMsg::from_reply(&vigil_world::world::commissioning_reply(&cfg, &s.id));
                let sent = vigil_world::world::care_plan(&s, &msg).unwrap();
                let exits = msg.map.as_ref().expect("the apartment's map is usable").zones_of(vigil_contract::ZoneKind::ApartmentExit);
                assert_eq!(exits.len(), 2, "{id}: the entry and the patio door");
                let direct = vigil_nodes::msg::CarePlanMsg::commissioned(home.thresholds(&id).unwrap(), &home.dispatch_policy, plan.profile.uses_walking_aid, exits);
                assert_eq!(sent, direct.unwrap(), "{id}");
            }
        }
    }
}

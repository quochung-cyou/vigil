//! The robot's mission (vigil-robot, unchanged): navigation, separation
//! monitoring, the fall-response state machine; and where the
//! robot is (vigil-mapping::localize): wheel odometry plus scan matching on
//! the provisioned map, from the dock it boots on.
//!
//! Provisioned from the confirmed map (`Setup`, then `Commissioned`, ledger
//! N-32), the mission always drives on its own estimate, from the
//! commissioned dock: no message carries the robot's pose from the host
//! (`ViewMsg`, ledger N-33). Its places are the
//! commissioned care places, and the resident's routes lead to the centres
//! of the confirmed bathroom-door and exit zones. The map's KeepOut
//! zones are lethal to its navigator. A new version is applied only on the
//! dock. A map the robot cannot use holds it there, saying why, never on an
//! older map.

use crate::msg::{
    CommissionState, CommissionedMsg, ConfirmedMapMsg, GridMsg, OdometryMsg, PoseEstimateMsg, PoseMsg, RobotMapMsg,
    RobotRep, RobotReq, RobotSetupMsg, SafetyStatusMsg,
};
use crate::node::Node;
use crate::radar_dsp::RadarDsp;
use vigil_contract::ZoneKind;
use vigil_core::care::{EventKind, Severity};
use vigil_mapping::localize::{Localizer, LocalizerConfig};
use vigil_mapping::{LaserScan, Se2, WheelOdometry};
use vigil_nav::geom::polygon_distance;
use vigil_nav::{Grid, Pose2, PursuitConfig};
use vigil_robot::mission::{HOLD_PREFIX, STOOD_DOWN_EVENT};
use vigil_robot::{Clearance, MissionManager, MissionOutput, MissionPlaces, Navigator, WorldView};

#[derive(Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct RobotNode {
    mission: Option<MissionManager>,
    /// The head radar's breathing pipeline (runs on the robot's computer), with
    /// the head radar's gate (`BreathingConfig::head_radar`).
    head_radar: RadarDsp,
    /// Localisation on the provisioned map.
    localizer: Option<Localizer>,
    odometry: Option<WheelOdometry>,
    /// The odometry pose when the previous scan ended: the base's motion
    /// since then is the motion during this revolution, for de-skewing it.
    last_scan_odom: Option<Se2>,
    /// The robot's own constants (`Setup`).
    setup: Option<RobotSetupMsg>,
    /// A `Commissioned` has arrived: the node runs on the confirmed map, and
    /// the mission drives on its own estimate only.
    commissioned: bool,
    /// The map version the robot runs on (`Commissioned`).
    applied: Option<(String, u32)>,
    /// A newer version, waiting for the robot to be on its dock.
    pending: Option<CommissionedMsg>,
    /// Why the robot holds with no mission at all (no map it may use), and
    /// the fall alerts it has not answered yet.
    hold: Option<String>,
    unanswered: usize,
    /// What a mission built later must know: the consent on file and the
    /// safety controller's latest status.
    consent: Option<bool>,
    safety: Option<SafetyStatusMsg>,
}

impl RobotNode {
    fn estimate(&self) -> PoseEstimateMsg {
        let (pose, q, s) = match &self.localizer {
            Some(l) => (l.pose(), l.last_quality, l.stats),
            None => (Se2::IDENTITY, 0.0, Default::default()),
        };
        PoseEstimateMsg {
            pose: PoseMsg {
                x: pose.x as f32,
                y: pose.y as f32,
                yaw: pose.th as f32,
            },
            quality: q as f32,
            scans_matched: s.matched as u32,
            scans_odometry_only: s.odometry_only as u32,
            relocalisations: s.relocalisations as u32,
        }
    }

    fn odometry(&mut self, o: OdometryMsg) {
        let odo = self.odometry.get_or_insert_with(|| WheelOdometry::new(Se2::IDENTITY));
        odo.update(o.left_m as f64, o.right_m as f64);
        let pose = odo.pose;
        if let Some(l) = self.localizer.as_mut() {
            l.predict(pose);
        }
    }

    fn correct(&mut self, ranges_m: &[Option<f32>], step_deg: f32) {
        let Some(now) = self.odometry.as_ref().map(|o| o.pose) else {
            return;
        };
        // The base at the start of this revolution, in the frame of its end.
        let start_in_end = now.between(&self.last_scan_odom.unwrap_or(now));
        self.last_scan_odom = Some(now);
        if let Some(l) = self.localizer.as_mut() {
            // The driver's self-mask first: rays onto the robot's own neck
            // tube are not the room (vigil_robot::lidar).
            let mut ranges_m = ranges_m.to_vec();
            vigil_robot::lidar::self_filter(&mut ranges_m, step_deg);
            let [mx, my] = vigil_robot::lidar::mount_xy();
            let scan = LaserScan {
                ranges_mm: ranges_m
                    .iter()
                    .map(|r| r.map_or(0, |m| (m as f64 * 1000.0).round().clamp(1.0, u16::MAX as f64) as u16))
                    .collect(),
                angle0_rad: 0.0,
                step_rad: (step_deg as f64).to_radians(),
                // The rays leave the C1, ahead of the base centre.
                origin_m: [mx as f64, my as f64],
            };
            // Each ray from where the base was when the C1 measured it.
            l.correct_moving(&scan, start_in_end, |i, n| vigil_robot::lidar::ray_time_fraction(i, n) as f64);
        }
    }

    /// A `Commissioned` message: applied now on the dock (or with no mission
    /// yet), else kept until the robot is back on it.
    fn commission(&mut self, msg: CommissionedMsg) -> CommissionState {
        self.commissioned = true;
        if self.mission.as_ref().is_some_and(|m| !m.is_docked()) {
            self.pending = Some(msg);
            return CommissionState::Pending;
        }
        self.apply(msg)
    }

    fn apply(&mut self, msg: CommissionedMsg) -> CommissionState {
        let built = match (&msg.map, self.setup.as_ref()) {
            (Err(e), _) => Err(e.clone()),
            (Ok(_), None) => Err("the robot's own constants (Setup) have not arrived".to_string()),
            (Ok(map), Some(setup)) => build(map, setup).map(|b| (map.map_id.clone(), map.version, b)),
        };
        match built {
            Ok((map_id, version, (nav, localizer, places, room_view))) => {
                match self.mission.as_mut() {
                    Some(m) => {
                        m.set_map(nav, places).expect("applied only on the dock");
                        // A new version drops the old one's room view; the one the robot
                        // was set up with (`Setup`) is in the site frame, so it holds.
                        m.set_room_view(room_view);
                        m.set_clearance(Clearance::Cleared);
                    }
                    None => {
                        let mut m = MissionManager::new(nav, places).with_room_view(room_view);
                        if let Some(c) = self.consent {
                            m.set_video_consent(c);
                        }
                        if let Some(s) = self.safety {
                            m.observe_safety(s.into());
                        }
                        self.mission = Some(m);
                    }
                }
                self.localizer = Some(localizer);
                self.odometry = None;
                self.last_scan_odom = None;
                self.hold = None;
                self.applied = Some((map_id.clone(), version));
                CommissionState::Applied { map_id, version }
            }
            Err(reason) => {
                // Never the older map instead: the robot holds on its dock.
                match self.mission.as_mut() {
                    Some(m) => m.set_clearance(Clearance::Hold(reason.clone())),
                    None => self.hold = Some(reason.clone()),
                }
                CommissionState::Refused(reason)
            }
        }
    }

    /// The robot with no mission, provisioned but holding: still on its dock,
    /// each fall alert answered once.
    fn held_tick(&mut self) -> RobotRep {
        let reason = self.hold.clone().unwrap_or_else(|| "it has no confirmed map".to_string());
        let events = (0..std::mem::take(&mut self.unanswered))
            .map(|_| (STOOD_DOWN_EVENT, Severity::Alert, format!("{HOLD_PREFIX}{reason}")))
            .collect();
        RobotRep::Tick(MissionOutput::docked(events).into())
    }

    /// The map version the robot runs on, if one was commissioned.
    pub fn commissioned_map(&self) -> Option<(&str, u32)> {
        self.applied.as_ref().map(|(id, v)| (id.as_str(), *v))
    }

    /// The navigator the mission plans with, once it has a map.
    pub fn navigator(&self) -> Option<&Navigator> {
        self.mission.as_ref().map(|m| m.navigator())
    }

    /// The mission, once it has a map: its places and the resident's routes
    /// it waits clear of (read only).
    pub fn mission(&self) -> Option<&MissionManager> {
        self.mission.as_ref()
    }
}

/// The navigator, localiser and places of a confirmed map's robot part, and
/// the room view the robot was set up with.
fn build(map: &ConfirmedMapMsg, setup: &RobotSetupMsg) -> Result<(Navigator, Localizer, MissionPlaces, Option<Grid>), String> {
    let robot: &RobotMapMsg = map.robot.as_ref().map_err(Clone::clone)?;
    let grid = robot.grid.to_grid()?;
    let room_view = setup.room_view.as_ref().map(GridMsg::to_grid).transpose().map_err(|e| format!("room view: {e}"))?;
    let mut nav = Navigator::new(&grid, setup.robot_radius_m, PursuitConfig::default());
    nav.set_keep_out(map.zones_of(ZoneKind::KeepOut));
    let d = robot.dock;
    let margin = nav.keep_out_inflation(setup.robot_radius_m);
    if nav.keep_out().iter().any(|p| polygon_distance(p, [d.x, d.y]) < margin) {
        return Err(format!("the dock lies within {margin:.3} m of a keep-out zone"));
    }
    let start = Se2::new(d.x as f64, d.y as f64, d.yaw as f64);
    let localizer = if robot.surfaces.is_empty() {
        Localizer::on_grid(&grid, start, LocalizerConfig::default())
    } else {
        Localizer::on_surfaces(&robot.surfaces, start, LocalizerConfig::default())?
    };
    let places = MissionPlaces {
        dock: d.into(),
        wait_point: robot.wait_point,
        standoff_m: setup.standoff_m,
        aid_size: setup.aid_size,
        aid_parked_yaw: robot.aid_parked_yaw,
        stand_up: robot.stand_up,
        // The resident's route places: the centres of the confirmed zones,
        // the first bathroom door's and every exit's, in map order.
        bathroom_door: map.zones_of(ZoneKind::BathroomDoor).first().map(|z| centre(z)),
        apartment_exits: map.zones_of(ZoneKind::ApartmentExit).iter().map(|z| centre(z)).collect(),
    };
    Ok((nav, localizer, places, room_view))
}

/// A polygon's centre (the mean of its points), as vigil-world
/// `mission_places` takes the route places from a layout's care zones.
fn centre(polygon: &[[f32; 2]]) -> [f32; 2] {
    let n = polygon.len() as f32;
    let sum = polygon.iter().fold([0.0f32; 2], |s, p| [s[0] + p[0], s[1] + p[1]]);
    [sum[0] / n, sum[1] / n]
}

impl Node for RobotNode {
    type Req = RobotReq;
    type Rep = RobotRep;

    fn handle(&mut self, req: RobotReq) -> RobotRep {
        match req {
            RobotReq::RadarConfigure(cfg) => {
                // The head radar's report gate, chosen on its own validation (vigil-radar).
                self.head_radar.configure_with(cfg, vigil_radar::breathing::BreathingConfig::head_radar());
                return RobotRep::Configured;
            }
            RobotReq::Radar(frame) => {
                let out = self.head_radar.push(&frame);
                // The mission reports the reading itself (product code, not the simulator).
                if let (Some(m), Some(e)) = (self.mission.as_mut(), out.estimate.as_ref()) {
                    m.observe_breathing(e);
                }
                return RobotRep::Radar(out);
            }
            RobotReq::Odometry(o) => {
                self.odometry(o);
                return RobotRep::Pose(self.estimate());
            }
            RobotReq::Setup(s) => {
                self.setup = Some(s);
                return RobotRep::Configured;
            }
            RobotReq::Commissioned(msg) => return RobotRep::Commissioned(self.commission(msg)),
            RobotReq::VideoConsent { emergency_video } if self.mission.is_none() => {
                self.consent = Some(emergency_video);
                return RobotRep::Ack;
            }
            RobotReq::Safety(status) if self.mission.is_none() => {
                self.safety = Some(status);
                return RobotRep::Ack;
            }
            // Provisioned but with no map it may use: the robot holds on its
            // dock, and answers each fall alert (the only alert it acts on) once.
            RobotReq::Alert(a) if self.mission.is_none() && self.commissioned => {
                if a.kind == EventKind::Fall {
                    self.unanswered += 1;
                }
                return RobotRep::Ack;
            }
            RobotReq::Tick(_) if self.mission.is_none() && self.commissioned => return self.held_tick(),
            _ => {}
        }
        if let RobotReq::Scan { ranges_m, step_deg } = &req {
            self.correct(ranges_m, *step_deg);
        }
        // The mission drives on its own estimate, from the commissioned dock
        // from the start: a mission exists only once a confirmed map was
        // applied, which seeds the localiser at the dock (`apply`).
        let own_pose = self.localizer.as_ref().map(|l| l.pose());
        let Some(m) = self.mission.as_mut() else {
            return RobotRep::Error("robot node not commissioned".into());
        };
        match req {
            RobotReq::Alert(a) => {
                m.on_alert(&a.into());
                RobotRep::Ack
            }
            RobotReq::Scan { ranges_m, step_deg } => {
                m.observe_scan(ranges_m, step_deg);
                RobotRep::Ack
            }
            RobotReq::Depth(frame) => {
                m.observe_depth(frame.t, &frame.image());
                RobotRep::Ack
            }
            RobotReq::VideoConsent { emergency_video } => {
                m.set_video_consent(emergency_video);
                RobotRep::Ack
            }
            RobotReq::Call { start, with } => {
                m.on_call(start, &with);
                RobotRep::Ack
            }
            RobotReq::Safety(status) => {
                m.observe_safety(status.into());
                RobotRep::Ack
            }
            RobotReq::Tick(view) => {
                let Some(p) = own_pose else {
                    return RobotRep::Error("robot node has no localiser".into());
                };
                let view: WorldView = view.seen_from(Pose2 { x: p.x as f32, y: p.y as f32, yaw: p.th as f32 });
                let rep = RobotRep::Tick(m.tick(&view).into());
                // A newer version waits for the dock (design E12).
                let docked = m.is_docked();
                if docked {
                    if let Some(msg) = self.pending.take() {
                        self.apply(msg);
                    }
                }
                rep
            }
            RobotReq::Setup(_) | RobotReq::Commissioned(_) | RobotReq::RadarConfigure(_) | RobotReq::Radar(_) | RobotReq::Odometry(_) => {
                unreachable!("handled above")
            }
        }
    }
}

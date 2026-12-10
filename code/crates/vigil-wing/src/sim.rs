//! The home in lockstep: the residents and the night staff move through the
//! wing, and every apartment's engine (`vigil_world::World`: its devices and
//! the product behind its bus) advances on the same clock, in the apartment
//! engine's order: people, cameras, care rules, robot control, robot body,
//! objects and radars, then frames.
//!
//! One run gives everything shown or analysed of the night: the wing's
//! overview (`WingRecording`), each apartment's own recording (the Twin
//! contract, `Recording`, with its camera perception) at full detail, and
//! the night's logs (`HomeNightLog`: the product's outputs with the truth
//! beside them) at any detail.
//!
//! Two kinds of night (`Nights`): the scripted showcase night (plan.rs, from
//! 02:00) and the residents' routine nights (routine.rs, 19:00 to 07:00),
//! seeded and different every night.

use crate::apartment::Apt;
use crate::door::PassDoor;
use crate::layout::{self, Wing};
use crate::plan::{tonight, NightPlan};
use crate::posture::{resident_frame, staff_frame};
use crate::recorder::{r3, r3p, round_frame};
use crate::resident::WingResident;
use crate::routine::{self, Follower, RoutinePlaces};
use crate::scoring::{self, Reference};
use crate::site;
use crate::walks::PeopleNav;
use crate::staff::StaffTeam;
use core::f32::consts::{FRAC_PI_2, PI};
use rayon::prelude::*;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use vigil_contract::*;
use vigil_core::care::{EventKind, Severity};
use vigil_day::places::FloorPlan;
use vigil_nav::Grid;
use vigil_nodes::bus::{LocalBus, ProductBus};

use vigil_world::resident::script::Script;
use vigil_nodes::insights_node::InsightsSleepModel;
use vigil_world::{devices, AptNow, Detail, InsightsRun, StepCost, World, WorldConfig};

/// Default progress period of `run_with_progress`, simulated seconds.
pub const PROGRESS_EVERY_S: f32 = 60.0;
/// Id of the showcase run (`WingMeta.id`); apartment recordings are `<id>_<apartment>`.
pub const RUN_ID: &str = "wing_night";
/// Id of a routine night's run (`routine_run_id(n)`).
pub const ROUTINE_RUN_PREFIX: &str = "wing_routine";

/// Which night the residents live.
#[derive(Clone, Debug, PartialEq)]
pub enum Nights {
    /// The showcase night: tonight's scripted plans (plan.rs), from 02:00.
    Scripted,
    /// Every resident's routine (routine.rs) over the run's window, which
    /// starts at `start_clock_s` on day `first_day` of the days seeded from
    /// `day_seed` (routine night n: first_day n, 19:00, 12 h).
    Routine { day_seed: u64, first_day: i64 },
}

#[derive(Clone, Debug)]
pub struct WingConfig {
    pub nights: Nights,
    pub detail: Detail,
    pub duration_s: f32,
    pub dt: f32,
    /// Frame period of the wing's overview (full detail only).
    pub frame_dt: f32,
    /// Frame period of each apartment's own recording (full detail only).
    pub apt_frame_dt: f32,
    /// Camera (perception) period of every room node.
    pub camera_dt: f32,
    /// Care-rule period of every room node.
    pub care_dt: f32,
    /// Robot control period.
    pub control_dt: f32,
    /// Wall clock at t = 0, seconds after midnight.
    pub start_clock_s: f32,
    /// The evening the run starts on and the site's timezone; with
    /// `start_clock_s` it dates every time of the run (`vigil_contract::calendar`).
    pub calendar: RunCalendar,
    /// Seed of the sensors' noise.
    pub seed: u64,
    /// The room nodes' perception model (perception/models).
    pub perception_model: PathBuf,
    /// The model's path as remote nodes see it (QNX), if different. Only an
    /// apartment whose product bus runs its nodes elsewhere gets it
    /// (`ProductBus::in_process`).
    pub perception_model_on_node: Option<PathBuf>,
    /// ANALYTICS' frozen sleep model for the room nodes' insights, once
    /// fitted (`vigil_insights fit`); None: the insights run without one
    /// (sleep is not scored).
    pub sleep_model: Option<SleepModelFile>,
    /// The room nodes' walker place bounds (perception/walker_place_bounds.json).
    pub place_bounds: PathBuf,
    /// A commissioning run (`vigil_wing_record --commissioning`,
    /// `WorldConfig::commissioning`): the nights that measure the place
    /// bounds again after an aid place moved. Never published.
    pub commissioning: bool,
    /// The cloud's device map replies every apartment is commissioned from
    /// (vigil-world `WorldConfig::device_map_replies`; the committed fixture).
    pub device_map_replies: PathBuf,
}

/// The frozen sleep model and the digest of the file it came from.
#[derive(Clone, Debug)]
pub struct SleepModelFile {
    pub model: InsightsSleepModel,
    pub digest: InputDigest,
}

impl SleepModelFile {
    /// Read and check a fitted model (`vigil_insights fit --out FILE`).
    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let model: InsightsSleepModel = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        model.validate().map_err(|e| format!("{}: {e}", path.display()))?;
        let digest = InputDigest { name: path.display().to_string(), sha256: crate::output::sha256_hex(&bytes) };
        Ok(SleepModelFile { model, digest })
    }
}

impl Default for WingConfig {
    /// The showcase night at full detail.
    fn default() -> Self {
        WingConfig {
            nights: Nights::Scripted,
            detail: Detail::Full,
            duration_s: 1080.0,
            dt: 0.01,
            frame_dt: 0.5,
            apt_frame_dt: 0.1,
            camera_dt: 0.2,
            care_dt: 0.1,
            control_dt: 0.05,
            start_clock_s: 2.0 * 3600.0,
            calendar: site::calendar(site::SHOWCASE_EVENING).expect("the showcase evening is a date"),
            seed: 11,
            perception_model: vigil_world::world::default_perception_model(),
            perception_model_on_node: None,
            sleep_model: None,
            place_bounds: vigil_world::place_bounds::PlaceBounds::path(),
            commissioning: false,
            device_map_replies: vigil_world::world::default_device_map_replies(),
        }
    }
}

impl WingConfig {
    /// Routine night `night` from 19:00 to 07:00 on the evening `calendar`,
    /// as logs (the analytics' input).
    pub fn routine(day_seed: u64, night: u32, calendar: RunCalendar) -> WingConfig {
        Self::routine_window(day_seed, night as i64, routine::NIGHT_START_S as f32, routine::NIGHT_S as f32, calendar)
    }

    /// The residents' routine from `start_clock_s` on day `first_day` for
    /// `duration_s` (e.g. 19:00 on day D−1 to 24:00 on day D: 29 h), as
    /// logs; `calendar` is the evening the window starts on.
    pub fn routine_window(day_seed: u64, first_day: i64, start_clock_s: f32, duration_s: f32, calendar: RunCalendar) -> WingConfig {
        WingConfig {
            nights: Nights::Routine { day_seed, first_day },
            detail: Detail::Log,
            duration_s,
            start_clock_s,
            calendar,
            // Sensor noise differs day to day as the routines do.
            seed: 11u64.wrapping_add_signed(1000 * first_day),
            ..WingConfig::default()
        }
    }

    /// The run's id: "wing_night", "wing_routine_n03" for a routine night,
    /// "wing_routine_d02_1900_104400s" for another window.
    pub fn run_id(&self) -> String {
        match &self.nights {
            Nights::Scripted => RUN_ID.into(),
            Nights::Routine { first_day, .. }
                if *first_day >= 0
                    && self.start_clock_s == routine::NIGHT_START_S as f32
                    && self.duration_s == routine::NIGHT_S as f32 =>
            {
                routine_run_id(*first_day as u32)
            }
            Nights::Routine { first_day, .. } => {
                let c = self.start_clock_s.round() as u32;
                format!("{ROUTINE_RUN_PREFIX}_d{first_day:02}_{:02}{:02}_{}s", c / 3600, c / 60 % 60, self.duration_s.round() as u32)
            }
        }
    }

    /// What every apartment engine runs with.
    pub fn world(&self) -> WorldConfig {
        WorldConfig {
            detail: self.detail,
            dt: self.dt,
            frame_dt: self.apt_frame_dt,
            start_clock_s: self.start_clock_s,
            perception_model: self.perception_model.clone(),
            perception_model_on_node: self.perception_model_on_node.clone(),
            insights: Some(self.insights()),
            place_bounds: self.place_bounds.clone(),
            commissioning: self.commissioning,
            device_map_replies: self.device_map_replies.clone(),
        }
    }

    /// The room nodes' insights for this run: the night named by its
    /// evening, over the run's span on the night clock.
    pub fn insights(&self) -> InsightsRun {
        let start = vigil_contract::calendar::night_clock(self.start_clock_s as f64);
        InsightsRun {
            night: self.calendar.date.clone(),
            window_start_s: start,
            window_end_s: start + self.duration_s as f64,
            model: self.sleep_model.as_ref().map(|m| m.model.clone()),
            inputs: self.sleep_model.iter().map(|m| m.digest.clone()).collect(),
        }
    }

    /// Seed of apartment `slot`'s sensor noise.
    pub fn apartment_seed(&self, slot: usize) -> u64 {
        self.seed + 10 * slot as u64
    }
}

/// Id of routine night `night`'s run ("wing_routine_n03").
pub fn routine_run_id(night: u32) -> String {
    format!("{ROUTINE_RUN_PREFIX}_n{night:02}")
}

/// Everything one run produces: the wing's overview, each apartment's own
/// recording with its camera perception (in apartment order; empty frames
/// at log detail) and that perception's measured timing, the night's logs,
/// and what the run cost.
pub struct HomeRun {
    pub wing: WingRecording,
    pub apartments: Vec<(Recording, PerceptionRecording)>,
    /// Per apartment, in the same order: how long each perception frame took
    /// the room node (wall clock, so written apart: `output::perception_timing_file`).
    pub perception_timing: Vec<PerceptionTiming>,
    pub logs: HomeNightLog,
    pub cost: CostReport,
    /// Per apartment, the robot's localisation error (its own estimate vs the
    /// true pose; scoring only, vigil-world::localisation).
    pub localisation: Vec<(String, vigil_world::localisation::LocalisationSummary)>,
    /// Per apartment, the robot's depth verdicts on reported falls with the
    /// truth beside each (scoring only, vigil-world::robot_sensors).
    pub robot_depth: Vec<(String, Vec<vigil_world::robot_sensors::DepthVerdictScore>)>,
    /// Every apartment's aid places its room node ran without their
    /// calibration, in apartment order (a commissioning run only): the
    /// night check fails the run and its manifest lists them.
    pub uncalibrated_aid_places: Vec<UncalibratedAidPlace>,
    /// Every carer's kneel beside a fallen resident (#254), by apartment id,
    /// in call order (staff.rs `KneelRecord`): the night check fails a
    /// fallback (story.rs `CARER_KNEEL`), and the run prints each.
    pub kneels: Vec<(String, crate::staff::KneelRecord)>,
}

impl HomeRun {
    /// Breathing estimates the home's radars reported (room nodes and robots).
    /// They live in each apartment's log; the wing overview carries none.
    pub fn breathing_estimates(&self) -> usize {
        self.logs.apartments.iter().map(|a| a.breathing.len()).sum()
    }
}

/// Where a run's time went.
#[derive(Clone, Debug, Default)]
pub struct CostReport {
    pub wall: Duration,
    pub simulated_s: f32,
    /// The home's own work on one thread: people, staff, staff calls, the reference, the overview frames.
    pub home: Duration,
    /// Thread time of every apartment, by part, summed (they run in parallel).
    pub apartments: StepCost,
    pub per_apartment: Vec<StepCost>,
    /// The ceiling cameras' radiometric render, every apartment in one batch
    /// per camera step (`vigil_world::render_cameras`), wall time.
    pub camera_batch: Duration,
    /// The renderer that did it ("cpu" or "gpu", vigil-optics' backend).
    pub camera_backend: &'static str,
}

impl CostReport {
    /// Wall seconds per simulated hour of the whole home.
    pub fn wall_s_per_sim_hour(&self) -> f64 {
        self.wall.as_secs_f64() / (self.simulated_s as f64 / 3600.0).max(1e-9)
    }

    /// Lines: each part's thread seconds per simulated second and share.
    pub fn lines(&self) -> Vec<String> {
        let sim = (self.simulated_s as f64).max(1e-9);
        let total = self.apartments.total().as_secs_f64() + self.home.as_secs_f64() + self.camera_batch.as_secs_f64();
        let mut out = vec![format!(
            "cost: {:.1} s wall for {:.0} s simulated ({:.2} s wall per simulated second, {:.0} s per simulated hour); {:.1} thread-s per simulated second over {} apartments",
            self.wall.as_secs_f64(),
            self.simulated_s,
            self.wall.as_secs_f64() / sim,
            self.wall_s_per_sim_hour(),
            total / sim,
            self.per_apartment.len()
        )];
        let batch = format!("camera render, batched ({}, wall)", self.camera_backend);
        let mut parts: Vec<(&str, Duration)> = vec![(batch.as_str(), self.camera_batch)];
        parts.extend(self.apartments.parts());
        parts.push(("home (people, staff, reference, overview)", self.home));
        for (name, d) in parts {
            out.push(format!(
                "  {:<42} {:>8.3} thread-s per simulated s  {:>5.1} %",
                name,
                d.as_secs_f64() / sim,
                100.0 * d.as_secs_f64() / total.max(1e-9)
            ));
        }
        let a = &self.apartments;
        if a.inferences > 0 {
            let per = |d: Duration| 1000.0 * d.as_secs_f64() / a.inferences as f64;
            out.push(format!(
                "  per camera frame ({} frames): perception {:.1} ms wall, {:.1} ms CPU; scene + sensor {:.1} ms wall, {:.1} ms CPU \
                 (CPU = the thread's CPU time: the cost without waiting for a core)",
                a.inferences,
                per(a.perception),
                per(a.perception_cpu),
                per(a.camera_render),
                per(a.camera_cpu)
            ));
        }
        out
    }
}

pub struct WingSim {
    pub cfg: WingConfig,
    pub wing: Wing,
    people_map: Grid,
    /// The wing's walls between their doors and its furniture, by name
    /// (vigil-world `footprint::named_obstacles`): what a kneeling carer
    /// keeps clear of with the doors, walkers and robots (staff.rs `kneel_scene`).
    kneel_obstacles: Vec<(String, vigil_nav::shape::Rect)>,
    /// The residents' walk planning (`walks`).
    nav: PeopleNav,
    pub plans: Vec<NightPlan>,
    pub residents: Vec<WingResident>,
    pub apts: Vec<Apt>,
    pub team: StaffTeam,
    /// The product's care rules on each apartment's truth (scoring only).
    references: Vec<Reference>,
    /// Each resident in their apartment or not, at every change.
    inside: Vec<Vec<(f32, bool)>>,
    frames: Vec<WingFrame>,
    /// Every staff-app command the night staff sent, with the room node's answer.
    staff_commands: Vec<WingStaffCommand>,
    /// The corridor's two fire doors (layout.rs `compartment_walls`; door.rs
    /// `PassDoor`), in the wing's frame; every wing frame carries them.
    pub corridor_doors: Vec<PassDoor>,
    /// Physics steps done: the next step's index, t = tick · dt. Every
    /// schedule (camera, care, control, frames) is a function of it, so it is
    /// the run's clock, and what a checkpoint resumes at (crate::checkpoint).
    tick: usize,
    /// Wall time of the home's own work and of the camera batches so far (the cost report).
    home_s: Duration,
    camera_batch: Duration,
}

/// Tonight's residents: the scripted showcase or each one's routine night,
/// with where each apartment's walking aid stands at the start (apartment frame).
/// Each apartment's plan, its resident, and where its walker starts
/// (apartment frame; None: `apartment::setup`'s default). A walker user's
/// walker starts where they left it (#79): on the scripted night, at their
/// habit place by the bed unless the plan leaves it out of reach; on a
/// routine window, where they leave it at the place the window starts.
fn residents_for(cfg: &WingConfig, wing: &Wing, fp: &FloorPlan) -> (Vec<NightPlan>, Vec<WingResident>, Vec<Option<vigil_nav::Pose2>>) {
    match &cfg.nights {
        Nights::Scripted => {
            let plans = tonight();
            let residents: Vec<WingResident> = plans
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let s = &wing.slots[i];
                    WingResident::new(&p.profile.id(), i, p.clone(), s.places, s.placement, wing.lounge)
                })
                .collect();
            let walkers = plans
                .iter()
                .zip(&residents)
                .enumerate()
                .map(|(i, (p, r))| r.bed_place().filter(|_| !p.aid_out_of_reach).map(|w| wing.slots[i].placement.pose_to_local(w)))
                .collect();
            (plans, residents, walkers)
        }
        Nights::Routine { day_seed, first_day } => {
            let script = Script::default();
            let mut plans = Vec::new();
            let mut residents = Vec::new();
            let mut walkers = Vec::new();
            for (i, profile) in vigil_day::residents::roster().into_iter().enumerate() {
                let s = &wing.slots[i];
                let pl = &s.placement;
                let night_plan = routine::routine_window(
                    &profile,
                    fp,
                    *day_seed,
                    *first_day,
                    cfg.start_clock_s.round() as u32,
                    cfg.duration_s.round() as u32,
                );
                let start = fp.spot(night_plan.start_place());
                let places = RoutinePlaces::new(&wing.apartment.layout, fp, s.places, pl);
                let follower = Follower::new(
                    night_plan,
                    places,
                    profile.aid_parking,
                    profile.rates(),
                    script.max_wait_for_aid_s,
                    pl.yaw_to_wing(PI),
                    pl.yaw_to_wing(-FRAC_PI_2),
                    pl.yaw_to_wing(0.0),
                );
                // A walker user's walker is where they leave it at the place the
                // window starts; anyone else's stands at that place, heading 0.
                walkers.push(Some(
                    follower.walker_start().map(|w| pl.pose_to_local(w)).unwrap_or(vigil_nav::Pose2 { x: start[0], y: start[1], yaw: 0.0 }),
                ));
                let plan = NightPlan::routine(profile);
                residents.push(WingResident::with_routine(&plan.profile.id(), i, plan.clone(), s.places, s.placement, wing.lounge, follower));
                plans.push(plan);
            }
            (plans, residents, walkers)
        }
    }
}

impl WingSim {
    /// The home with every apartment's product in this process.
    pub fn new(cfg: WingConfig) -> Self {
        let n = layout::build().slots.len();
        Self::with_buses(cfg, (0..n).map(|_| Box::new(LocalBus::default()) as Box<dyn ProductBus + Send>).collect())
    }

    /// The home with apartment `slot`'s product behind `bus` (e.g. the node
    /// processes on QNX) and every other apartment's in this process.
    pub fn with_bus_for(cfg: WingConfig, slot: usize, bus: Box<dyn ProductBus + Send>) -> Self {
        let n = layout::build().slots.len();
        let mut bus = Some(bus);
        let buses = (0..n)
            .map(|i| match (i == slot).then(|| bus.take()).flatten() {
                Some(b) => b,
                None => Box::new(LocalBus::default()) as Box<dyn ProductBus + Send>,
            })
            .collect();
        Self::with_buses(cfg, buses)
    }

    /// `buses`: one product bus per apartment, in apartment order.
    pub fn with_buses(cfg: WingConfig, buses: Vec<Box<dyn ProductBus + Send>>) -> Self {
        let wing = layout::build();
        let fp = FloorPlan::new(&wing.apartment);
        let (plans, residents, walkers) = residents_for(&cfg, &wing, &fp);
        assert_eq!(buses.len(), wing.slots.len(), "one product bus per apartment");
        assert_eq!(plans.len(), wing.slots.len(), "one resident per apartment");
        let world = cfg.world();
        let apts: Vec<Apt> = buses
            .into_iter()
            .enumerate()
            .map(|(i, bus)| Apt::new(i, &wing, &plans[i], walkers[i], &world, cfg.apartment_seed(i), bus))
            .collect();
        let team = StaffTeam::new(&wing);
        // The reference rules are provisioned with each room node's own care plan.
        let references = apts.iter().map(|a| Reference::new(a.world.provisioned_plan())).collect();
        let inside = residents
            .iter()
            .map(|r: &WingResident| vec![(0.0, wing.slot_at(r.pos) == Some(r.slot))])
            .collect();
        let corridor_doors = layout::CORRIDOR_DOOR_IDS.iter().map(|id| PassDoor::new(&wing.layout, id, id, cfg.start_clock_s)).collect();
        WingSim {
            corridor_doors,
            people_map: wing.map.inflated(crate::give_way::BODY_RADIUS_M),
            kneel_obstacles: vigil_world::footprint::named_obstacles(&wing.layout),
            nav: PeopleNav::new(&wing, fp),
            cfg,
            wing,
            plans,
            residents,
            apts,
            team,
            references,
            inside,
            frames: Vec::new(),
            staff_commands: Vec::new(),
            tick: 0,
            home_s: Duration::ZERO,
            camera_batch: Duration::ZERO,
        }
    }

    /// What fed every room node's care engine (shown in `meta.postureSource`):
    /// the model by its file and its sha256 (the run's manifest lists the
    /// full digest as an input), so a model replaced in place is told apart.
    pub fn posture_source(&self) -> String {
        let model = &self.cfg.perception_model;
        let file = model.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let bytes = std::fs::read(model).unwrap_or_else(|e| panic!("the room nodes' perception model {}: {e}", model.display()));
        let sha = crate::output::sha256_hex(&bytes);
        format!(
            "camera perception: radiometric IR render (vigil-optics) -> {file} (sha256 {}…) via tract (vigil-perception), on each room node behind its product bus",
            &sha[..16]
        )
    }

    fn step_people(&mut self, t: f32) {
        let dt = self.cfg.dt;
        let walkers: Vec<Option<vigil_nav::Pose2>> = self.apts.iter().map(|a| a.walker_seen()).collect();
        for i in 0..self.residents.len() {
            let mut ctx = self.team.ctx_for(t, i);
            ctx.walker = walkers[i];
            // Their own apartment's robot, where it stands (it stays in its apartment).
            let rp = self.apts[i].world.robot_pose();
            ctx.robot = Some(self.apts[i].placement.to_wing([rp.x, rp.y]));
            ctx.bath_door_rad = self.apts[i].bath_door.open_rad();
            self.residents[i].step(t, dt, ctx, &mut self.nav);
            let here = self.wing.slot_at(self.residents[i].pos) == Some(i);
            if self.inside[i].last().is_some_and(|l| l.1 != here) {
                self.inside[i].push((t, here));
            }
        }
        // The carers' staff-app commands, to their apartment's room node. They
        // follow the protocol, so the node applies them, except the plan's
        // scripted carer error [D], which it must refuse; anything else means
        // the staff model and the product disagree.
        let bath_doors: Vec<f32> = self.apts.iter().map(|a| a.bath_door.open_rad()).collect();
        // What a carer kneeling by a fallen resident keeps clear of now (#254):
        // asked only as they choose or reach a kneel point.
        let (apts, corridor, wing, obstacles) = (&self.apts, &self.corridor_doors, &self.wing, &self.kneel_obstacles);
        let night = crate::door::night_programme(self.cfg.start_clock_s + t);
        let kneel_scene = |_resident: usize, at: [f32; 2]| {
            let doors: Vec<vigil_contract::DoorFrame> = apts.iter().flat_map(|a| a.wing_door_frames(night)).chain(corridor.iter().map(|d| d.frame())).collect();
            let walkers: Vec<vigil_nav::Pose2> = apts.iter().filter_map(|a| a.walker_seen()).collect();
            let robots: Vec<[f32; 2]> = apts.iter().map(|a| a.robot_frame().position).collect();
            crate::staff::kneel_scene(wing, obstacles, &doors, &walkers, &robots, at)
        };
        for c in self.team.step(t, dt, &self.residents, &walkers, &bath_doors, &kneel_scene, &self.wing, &self.people_map) {
            let apt = &mut self.apts[c.slot];
            let (command_id, outcome) =
                apt.world.staff_command(t, c.episode, c.action, &c.by, c.post_fall.clone(), &c.message);
            let expected = match c.scripted_error {
                false => outcome == CommandOutcome::Applied,
                true => matches!(outcome, CommandOutcome::Rejected { .. }),
            };
            assert!(expected, "{}: {}'s {:?} at {t:.1} s: {outcome:?}", apt.id, c.by, c.action);
            self.staff_commands.push(WingStaffCommand {
                t,
                apartment_id: apt.id.clone(),
                episode: c.episode,
                action: c.action,
                by: c.by,
                post_fall: c.post_fall,
                command_id,
                note: c.message,
                outcome,
            });
        }
        // Each bathroom door follows the hands on it this step: its resident's,
        // then a carer's arriving for a long stay (door.rs).
        for (i, apt) in self.apts.iter_mut().enumerate() {
            apt.bath_door.step(self.residents[i].bath_door_set, self.team.opens_bath_door(i), dt);
        }
        // The doors with a closer open for whoever is in their way and turn
        // back to rest behind them (door.rs `PassDoor`): every resident and
        // carer, wherever they are.
        let clock = self.cfg.start_clock_s + t;
        let people: Vec<crate::door::Passer> =
            self.residents.iter().map(|r| (r.id.as_str(), r.pos, r.yaw)).chain(self.team.members.iter().map(|m| (m.id.as_str(), m.pos, m.yaw))).collect();
        let body = crate::give_way::BODY_RADIUS_M;
        for apt in self.apts.iter_mut() {
            apt.entry_door.step(&people, body, clock, dt);
        }
        for d in self.corridor_doors.iter_mut() {
            d.step(&people, body, clock, dt);
        }
    }

    /// Every apartment's view of the people now (its frame).
    fn nows<'a>(apts: &[Apt], wing: &Wing, residents: &'a [WingResident], team: &StaffTeam) -> Vec<AptNow<'a>> {
        apts.iter().map(|a| a.now(wing, residents, team)).collect()
    }

    /// After a care tick: the night staff take the calls the room nodes'
    /// episodes made (the product's dispatch decision on the home's policy),
    /// and the reference (the same rules on the truth) runs for scoring.
    fn after_care(&mut self, t: f32, alerts: Vec<Vec<vigil_care::Alert>>) {
        let clock = self.cfg.start_clock_s + t;
        for (i, _raised) in alerts.into_iter().enumerate() {
            for call in self.apts[i].world.take_calls() {
                self.team.call(t, i, i, call, self.plans[i].carer_error);
            }
            // The reference: the same rules on the truth, at the same tick.
            let r = &self.residents[i];
            let home = self.wing.slot_at(r.pos) == Some(i);
            let truth = if home { r.state } else { vigil_core::state::PersonState::OutOfView };
            // Where a perfect camera would see them, in the site frame (the
            // wing's), as the provisioned plan's exit zones and the coverage
            // its door alerts are scored by (`World::exits_seen`) are.
            let pos = home.then_some(r.pos);
            self.references[i].observe(t, clock, truth, self.apts[i].world.aid_distance(), pos);
        }
    }

    fn record_frame(&mut self, t: f32) {
        let mut people = Vec::new();
        for r in &self.residents {
            let here = self.wing.slot_at(r.pos);
            // What the resident's own room node reports, wherever they truly are
            // (a product output; `apartment_id` beside it is the truth).
            let perceived = Some(self.apts[r.slot].world.perceived_state());
            let f = resident_frame(r);
            people.push(WingPerson {
                id: f.id,
                role: f.role,
                apartment_id: here.map(|s| self.wing.slots[s].id.clone()),
                position: f.position,
                yaw_rad: f.yaw_rad,
                posture: f.posture,
                support_height_m: f.support_height_m,
                truth_state: f.truth_state,
                perceived_state: perceived,
            });
        }
        for m in &self.team.members {
            let f = staff_frame(m);
            people.push(WingPerson {
                id: f.id,
                role: f.role,
                apartment_id: self.wing.slot_at(m.pos).map(|s| self.wing.slots[s].id.clone()),
                position: f.position,
                yaw_rad: f.yaw_rad,
                posture: f.posture,
                support_height_m: 0.0,
                truth_state: f.truth_state,
                perceived_state: None,
            });
        }
        let robots = self.apts.iter().map(|a| a.robot_frame()).collect();
        let objects = self.apts.iter().map(|a| a.walker_frame()).collect();
        // Every apartment's door leaves, by their ids in the wing's layout (`apt-N/door-bath`,
        // `apt-N/door-entry`, `apt-N/door-patio`), then the corridor's fire doors.
        let night = crate::door::night_programme(self.cfg.start_clock_s + t);
        let doors = self.apts.iter().flat_map(|a| a.wing_door_frames(night)).chain(self.corridor_doors.iter().map(|d| d.frame())).collect();
        self.frames.push(round_frame(WingFrame { t, people, robots, objects, doors }));
    }

    pub fn run(self) -> HomeRun {
        self.run_with_progress(PROGRESS_EVERY_S, |_| {})
    }

    /// Run, calling `progress(t)` every `every_s` of simulated time (the
    /// camera pipelines make a full night take long enough to want an ETA).
    pub fn run_with_progress(mut self, every_s: f32, mut progress: impl FnMut(f32)) -> HomeRun {
        let started = Instant::now();
        let steps = self.steps();
        self.advance_to(steps, every_s, &mut progress);
        self.finish_run(started.elapsed())
    }

    /// What the run has become (crate::checkpoint). Every field is named, so
    /// a field added to `WingSim` does not compile until it is classified as
    /// state (carried) or as what `WingSim::new` builds.
    pub(crate) fn export_state(&mut self) -> Result<crate::checkpoint::WingSimState, String> {
        let WingSim {
            cfg: _,
            wing: _,
            people_map: _,
            kneel_obstacles: _,
            // The residents' walk planning: the floor plan and the planners `WingSim::new`
            // builds, whose caches change no plan (vigil-world gait.rs `WalkPlanner`), and
            // the plans' CPU times, a cost meter of this process.
            nav: _,
            plans: _,
            residents,
            apts,
            team,
            references,
            inside,
            frames,
            staff_commands,
            corridor_doors,
            tick,
            // Wall time of this process's work (the cost report): a resumed run counts its own.
            home_s: _,
            camera_batch: _,
        } = self;
        let apts = apts
            .iter_mut()
            .map(|a| {
                let Apt { slot: _, id: _, placement: _, world, bath_door, entry_door } = a;
                Ok(crate::checkpoint::AptState { world: world.export_state()?, bath_door: *bath_door, entry_door: entry_door.state() })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(crate::checkpoint::WingSimState {
            tick: *tick as u64,
            residents: residents.iter().map(|r| r.export_state()).collect(),
            apts,
            team: team.clone(),
            references: references.clone(),
            inside: inside.clone(),
            frames: frames.clone(),
            staff_commands: staff_commands.clone(),
            corridor_doors: corridor_doors.iter().map(PassDoor::state).collect(),
        })
    }

    /// Continue from `s` (`export_state` of a run built from the same configuration).
    pub(crate) fn import_state(&mut self, s: crate::checkpoint::WingSimState) -> Result<(), String> {
        let crate::checkpoint::WingSimState {
            tick,
            residents,
            apts,
            team,
            references,
            inside,
            frames,
            staff_commands,
            corridor_doors,
        } = s;
        let steps = self.steps() as u64;
        if tick > steps {
            return Err(format!("the checkpoint is at step {tick}, past this run's {steps}"));
        }
        let counts = [
            ("residents", residents.len(), self.residents.len()),
            ("apartments", apts.len(), self.apts.len()),
            ("references", references.len(), self.references.len()),
            ("corridor doors", corridor_doors.len(), self.corridor_doors.len()),
        ];
        for (what, have, want) in counts {
            if have != want {
                return Err(format!("the checkpoint has {have} {what}, this run {want}"));
            }
        }
        for (r, s) in self.residents.iter_mut().zip(residents) {
            r.import_state(s)?;
        }
        for (a, s) in self.apts.iter_mut().zip(apts) {
            let crate::checkpoint::AptState { world, bath_door, entry_door } = s;
            a.world.import_state(world)?;
            a.bath_door = bath_door;
            a.entry_door.set_state(entry_door);
        }
        self.team = team;
        self.references = references;
        self.inside = inside;
        self.frames = frames;
        self.staff_commands = staff_commands;
        for (d, s) in self.corridor_doors.iter_mut().zip(corridor_doors) {
            d.set_state(s);
        }
        self.tick = tick as usize;
        Ok(())
    }

    /// Physics steps in the whole run.
    pub fn steps(&self) -> usize {
        (self.cfg.duration_s / self.cfg.dt).round() as usize
    }

    /// Physics steps done so far (the next step's index).
    pub fn tick(&self) -> usize {
        self.tick
    }

    /// Run the physics steps from where the run is up to step `end` (not
    /// included; at most the run's `steps`), calling `progress(t)` every
    /// `every_s` of simulated time.
    pub fn advance_to(&mut self, end: usize, every_s: f32, progress: &mut impl FnMut(f32)) {
        let c = self.cfg.clone();
        let full = c.detail == Detail::Full;
        let n_progress = (every_s / c.dt).round().max(1.0) as usize;
        let every = |period: f32| (period / c.dt).round().max(1.0) as usize;
        let (n_cam, n_care, n_ctrl, n_frame, n_apt_frame) = (
            every(c.camera_dt),
            every(c.care_dt),
            every(c.control_dt),
            every(c.frame_dt),
            every(c.apt_frame_dt),
        );
        let end = end.min(self.steps());
        let (mut home_s, mut camera_batch) = (self.home_s, self.camera_batch);
        while self.tick < end {
            let i = self.tick;
            let t = i as f32 * c.dt;
            let h0 = Instant::now();
            self.step_people(t);
            home_s += h0.elapsed();
            let (cam, care, ctrl, rec) = (i % n_cam == 0, i % n_care == 0, i % n_ctrl == 0, full && i % n_apt_frame == 0);
            // Each apartment's step, in the apartment engine's order. The
            // apartments are independent (their own devices and product bus),
            // so they run in parallel, one apartment per task; on a camera
            // step their scenes are rendered together in one batch between.
            let alerts: Vec<Vec<vigil_care::Alert>> = {
                let nows = Self::nows(&self.apts, &self.wing, &self.residents, &self.team);
                let mut images: Vec<Option<_>> = if cam {
                    let scenes: Vec<_> =
                        self.apts.par_iter_mut().zip(nows.par_iter()).map(|(a, now)| a.world.camera_scene(t, now)).collect();
                    let r0 = Instant::now();
                    let cams: Vec<_> = self.apts.iter().zip(&scenes).map(|(a, s)| (&a.world, s)).collect();
                    let images = vigil_world::render_cameras(&cams);
                    camera_batch += r0.elapsed();
                    images.into_iter().map(Some).collect()
                } else {
                    self.apts.iter().map(|_| None).collect()
                };
                self.apts
                    .par_iter_mut()
                    .zip(nows.par_iter())
                    .zip(images.par_iter_mut())
                    .map(|((a, now), image)| {
                        if let Some(image) = image.take() {
                            a.world.camera_frame(t, now, image);
                        }
                        let raised = if care { a.world.step_care(t) } else { Vec::new() };
                        if ctrl {
                            a.world.step_mission(i as u64, now);
                        }
                        a.world.step_physics(i as u64, now);
                        if rec {
                            a.world.record_frame(i as u64, now);
                        }
                        raised
                    })
                    .collect()
            };
            let h1 = Instant::now();
            if care {
                self.after_care(t, alerts);
            }
            if full && i % n_frame == 0 {
                self.record_frame(t);
            }
            home_s += h1.elapsed();
            if i > 0 && i % n_progress == 0 {
                progress(t);
            }
            self.tick += 1;
        }
        (self.home_s, self.camera_batch) = (home_s, camera_batch);
    }

    /// The run's outputs, once every step is done (`advance_to(steps())`);
    /// `wall`: the wall time the cost report states.
    pub fn finish_run(self, wall: Duration) -> HomeRun {
        assert_eq!(self.tick, self.steps(), "finish_run before the last step");
        let mut apartments = StepCost::default();
        let per_apartment: Vec<StepCost> = self.apts.iter().map(|a| *a.world.cost()).collect();
        for p in &per_apartment {
            apartments.add(p);
        }
        let cost = CostReport {
            wall,
            simulated_s: self.cfg.duration_s,
            home: self.home_s,
            apartments,
            per_apartment,
            camera_batch: self.camera_batch,
            camera_backend: vigil_world::camera_backend(),
        };
        let mut run = self.finish();
        run.cost = cost;
        run
    }

    fn summaries(&self) -> Vec<ApartmentSummary> {
        self.apts
            .iter()
            .map(|a| {
                let node_id = a.world.setup().node_id();
                let events: Vec<&CareEvent> = a.world.events().iter().collect();
                let node = |s: Severity| events.iter().filter(|e| e.source == node_id && e.severity == s).count() as u32;
                let r = &self.residents[a.slot];
                let plan = &self.plans[a.slot];
                let coverage = scoring::Coverage::of(a.world.exits_seen());
                let (detection, false_alerts) = scoring::score(&self.references[a.slot].alerts, &events, &node_id, &coverage);
                // From the alert that called staff to staff with the resident.
                let staff_response_s = self
                    .team
                    .calls
                    .iter()
                    .find(|c| c.slot == a.slot)
                    .and_then(|c| c.arrived_t.map(|arr| arr - c.alerted_t));
                let samples: Vec<&BreathingSample> =
                    a.world.breathing().iter().filter(|b| b.source == node_id).collect();
                let mae = (!samples.is_empty())
                    .then(|| samples.iter().map(|b| (b.rate_bpm - b.truth_bpm).abs()).sum::<f32>() / samples.len() as f32);
                ApartmentSummary {
                    apartment_id: a.id.clone(),
                    resident_id: r.id.clone(),
                    night: plan.summary(),
                    alerts: node(Severity::Alert),
                    alarms: node(Severity::Alarm),
                    staff_response_s,
                    breathing_estimates: samples.len() as u32,
                    breathing_mean_abs_error_bpm: mae,
                    detection,
                    false_alerts,
                }
            })
            .collect()
    }

    /// The physics notes of this run (the apartments' and the wing's).
    fn notes(posture_source: &str) -> Vec<String> {
        let mut notes = World::physics_notes();
        notes.push("Home: eight standard apartments (the same apartment layout, moved and turned) along one corridor; each apartment runs the same apartment engine (vigil-world): its room node (camera perception, care rules, ceiling radar) and its robot (mission, planner, LiDAR, head radar), all behind the apartment's product bus.".into());
        notes.push(format!("Room-node posture input: {posture_source}."));
        notes
    }

    /// The night's logs: per apartment, the product's outputs and the truth.
    fn logs(
        &self,
        run_id: &str,
        visits: &[StaffVisitRecord],
        episodes: &[Vec<AlarmEpisode>],
        insights: &[Option<RoomNodeInsights>],
    ) -> HomeNightLog {
        let change = |v: &[(f32, vigil_core::state::PersonState)]| v.iter().map(|&(t, state)| StateChange { t, state }).collect();
        let flags = |v: &[(f32, bool)]| v.iter().map(|&(t, on)| FlagChange { t, on }).collect();
        let apartments = self
            .apts
            .iter()
            .map(|a| {
                let r = &self.residents[a.slot];
                ApartmentNightLog {
                    apartment_id: a.id.clone(),
                    resident_id: r.id.clone(),
                    events: a.world.events().to_vec(),
                    perceived: change(a.world.perceived_changes()),
                    breathing: a.world.breathing().to_vec(),
                    episodes: episodes[a.slot].clone(),
                    robot: a
                        .world
                        .robot_modes()
                        .iter()
                        .map(|(t, mode, note)| RobotModeChange { t: *t, mode: *mode, note: note.clone() })
                        .collect(),
                    robot_legs: a.world.robot_legs().to_vec(),
                    // The room node's own insights over the run (its InsightsFinish report, over its bus).
                    insights: insights[a.slot].clone(),
                    truth: NightTruth {
                        states: change(&r.transitions),
                        asleep: flags(&r.sleep_changes),
                        in_apartment: flags(&self.inside[a.slot]),
                        reference_alerts: self.references[a.slot].alerts.iter().map(|r| ReferenceAlert { t: r.t, kind: r.kind }).collect(),
                        // The robot delivers no aid (walker delivery descoped
                        // 2026-11-15): the field reads only in logs recorded before.
                        aid_deliveries: Vec::new(),
                        // Every pendant press and how its transmissions fared (the World's).
                        pendant_presses: a.world.pendant_presses().to_vec(),
                    },
                }
            })
            .collect();
        HomeNightLog {
            contract_version: CONTRACT_VERSION,
            run_id: run_id.into(),
            night: match &self.cfg.nights {
                Nights::Scripted => 0,
                Nights::Routine { first_day, .. } => (*first_day).max(0) as u32,
            },
            day_seed: match &self.cfg.nights {
                Nights::Scripted => None,
                Nights::Routine { day_seed, .. } => Some(*day_seed),
            },
            start_clock_s: self.cfg.start_clock_s,
            calendar: Some(self.cfg.calendar.clone()),
            duration_s: self.cfg.duration_s,
            generator: format!("vigil-wing {}", env!("CARGO_PKG_VERSION")),
            apartments,
            visits: visits.to_vec(),
        }
    }

    fn finish(mut self) -> HomeRun {
        // The room nodes' recorded alarm episodes (the one lifecycle, vigil_care::episode).
        let episodes: Vec<Vec<AlarmEpisode>> = self.apts.iter_mut().map(|a| a.world.episodes()).collect();
        // Every record the room nodes uplinked, in time order (apartments in slot order at equal times).
        let mut episode_updates: Vec<EpisodeUpdate> = self.apts.iter().flat_map(|a| a.world.episode_updates()).collect();
        episode_updates.sort_by(|a, b| a.t.secs().total_cmp(&b.t.secs()));
        // The room nodes' insights: each node gets the run's events, then reports its night.
        let insights: Vec<Option<RoomNodeInsights>> = self.apts.iter_mut().map(|a| a.world.insights()).collect();
        let summaries = self.summaries();
        let localisation = self.apts.iter().map(|a| (a.id.clone(), a.world.localisation())).collect();
        let robot_depth = self.apts.iter().map(|a| (a.id.clone(), a.world.depth_verdicts().to_vec())).collect();
        let uncalibrated_aid_places = self.apts.iter().flat_map(|a| a.world.uncalibrated_aid_places().to_vec()).collect();
        let kneels: Vec<(String, crate::staff::KneelRecord)> = self.team.calls.iter().flat_map(|c| c.kneels.iter().map(|k| (self.wing.slots[c.slot].id.clone(), k.clone()))).collect();
        let posture_source = self.posture_source();
        let c = &self.cfg;
        let run_id = c.run_id();
        let (title, description) = match &c.nights {
            Nights::Scripted => (
                "A night in the east wing: eight apartments, two night staff".to_string(),
                format!(
                    "{} to {}, one plan per apartment: {}. Two night staff answer the calls.",
                    clock_hm(c.start_clock_s),
                    clock_hm(c.start_clock_s + c.duration_s),
                    self.plans.iter().map(|p| format!("room {}: {}", p.profile.number, p.summary().to_lowercase())).collect::<Vec<_>>().join("; ")
                ),
            ),
            Nights::Routine { day_seed, first_day } => (
                format!(
                    "The east wing's routine from {} on day {first_day}, {:.1} h",
                    clock_hm(c.start_clock_s),
                    c.duration_s / 3600.0
                ),
                format!("Every resident's own routine (evening, bedtime, sleep, awakenings, toilet trips, waking), from the seeded daily behaviour model (day seed {day_seed} + day), with the night staff answering the calls."),
            ),
        };
        let meta = WingMeta {
            contract_version: CONTRACT_VERSION,
            id: run_id.clone(),
            title,
            description,
            start_clock_s: c.start_clock_s,
            calendar: Some(c.calendar.clone()),
            duration_s: c.duration_s,
            frame_rate_hz: 1.0 / c.frame_dt,
            generator: format!("vigil-wing {}", env!("CARGO_PKG_VERSION")),
            posture_source: posture_source.clone(),
            physics_notes: Self::notes(&posture_source),
            sources: vec![
                "Corridor and door widths: Approved Document M vol 2 (2015, with 2020 and 2024 amendments) 3.14(b)-(c) (corridors 1200 mm, passing places 1800 mm) and Table 2 (door effective clear widths 800-825 mm); Approved Document B vol 2 Table 2.3 (escape route widths); gov.uk".into(),
                "Fire doors: Approved Document B vol 2 2.42 (bedroom doors E 30), 2.45 (free-swing closers, hold-open devices), Table 2.1 (travel 9 m one direction, 18 m more than one), Appendix C 5 (self-closing devices); HM Government, Fire safety risk assessment: residential care premises (2006), pp. 29-30, 34, 85".into(),
                "Night staffing (2 care workers for 8 residents), response timings and room sizes: [D]".into(),
            ],
            // Set by the recorder after its acceptance check (story.rs).
            acceptance: None,
        };
        let apartments: Vec<WingApartment> = self.wing.apartments();
        for (a, r) in apartments.iter().zip(&self.residents) {
            assert_eq!(a.resident_id, r.id, "{}: the run's resident is the roster's", a.id);
        }
        let residents = self
            .plans
            .iter()
            .map(|p| ResidentInfo { room: format!("apt-{}/bedroom", p.profile.number), ..p.profile.info() })
            .collect();
        let staff = self
            .team
            .members
            .iter()
            .map(|m| StaffInfo {
                id: m.id.clone(),
                display_name: m.name.clone(),
                role_title: m.title.clone(),
                station: r3p(m.station),
            })
            .collect();
        let visits: Vec<StaffVisitRecord> = self
            .team
            .calls
            .iter()
            .map(|c| StaffVisitRecord {
                staff_id: c.staff.map(|i| self.team.members[i].id.clone()).unwrap_or_default(),
                apartment_id: self.wing.slots[c.slot].id.clone(),
                reason: c.reason,
                alerted_t: c.alerted_t,
                acknowledged_t: c.acknowledged_t,
                arrived_t: c.arrived_t,
                left_t: c.left_t,
                walk_m: (c.walk_m * 10.0).round() / 10.0,
            })
            .collect();
        let logs = self.logs(&run_id, &visits, &episodes, &insights);
        // The wing's events are the apartments' own alerts, robot and staff
        // events, in time order. State changes and breathing stay in each
        // apartment's recording and in the logs (the wing's pages do not use them).
        let mut events: Vec<WingEvent> = self
            .apts
            .iter()
            .flat_map(|a| {
                a.world.events().iter().filter(|e| wing_carries(e)).map(|e| WingEvent {
                    apartment_id: Some(a.id.clone()),
                    event: CareEvent { t: r3(e.t), ..e.clone() },
                })
            })
            .collect();
        events.sort_by(|a, b| a.event.t.total_cmp(&b.event.t));
        let breathing: Vec<BreathingSample> = Vec::new();
        let wing = WingRecording {
            meta: meta.clone(),
            layout: self.wing.layout,
            spaces: self.wing.spaces,
            apartments: apartments.clone(),
            residents,
            staff,
            robot: devices::robot_spec(),
            frames: self.frames,
            events,
            breathing,
            visits,
            summaries,
            episodes: episodes.iter().flatten().cloned().collect(),
            episode_updates,
            staff_commands: std::mem::take(&mut self.staff_commands),
        };
        let start_clock = meta.start_clock_s;
        let (apartments, perception_timing): (Vec<_>, Vec<_>) = self
            .apts
            .into_iter()
            .zip(&self.plans)
            .zip(&apartments)
            .map(|((a, plan), info)| {
                let meta = RecordingMeta {
                    contract_version: CONTRACT_VERSION,
                    id: apartment_recording_id(&meta.id, &a.id),
                    title: format!("{}, a night from {}: {}", info.name, clock_hm(start_clock), plan.summary()),
                    description: plan.story(start_clock),
                    start_clock_s: meta.start_clock_s,
                    calendar: meta.calendar.clone(),
                    duration_s: meta.duration_s,
                    frame_rate_hz: 1.0 / c.apt_frame_dt,
                    generator: meta.generator.clone(),
                    physics_notes: meta.physics_notes.clone(),
                    apartment: Some(ApartmentRef {
                        home_id: meta.id.clone(),
                        id: a.id.clone(),
                        number: info.number,
                        name: info.name.clone(),
                        long_bathroom_s: plan.long_bathroom_s(),
                        wander_risk: plan.wander_risk(),
                        world_seed: Some(c.apartment_seed(a.slot)),
                    }),
                };
                let (rec, perception, timing) = a.world.finish(meta);
                ((rec, perception), timing)
            })
            .unzip();
        HomeRun { wing, apartments, perception_timing, logs, cost: CostReport::default(), localisation, robot_depth, uncalibrated_aid_places, kneels }
    }
}

/// "HH:MM" for seconds after midnight.
fn clock_hm(s: f32) -> String {
    let c = s.round() as u32 % 86_400;
    format!("{:02}:{:02}", c / 3600, c / 60 % 60)
}

/// Whether the wing's overview carries an apartment's event: every event
/// but the room node's state changes, which only the apartment's own
/// recording and the logs keep (the one rule for the wing and its check).
pub fn wing_carries(e: &CareEvent) -> bool {
    e.kind != EventKind::StateChanged
}

/// Recording id of an apartment of a home run ("wing_night_apt-3").
pub fn apartment_recording_id(run_id: &str, apartment_id: &str) -> String {
    format!("{run_id}_{apartment_id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The robot's LiDAR scans are due on the tick count and the World looks
    /// for one on each control tick; its D435 frames are captured on recorded
    /// frames (vigil_world::robot_sensors::SensorTicks). So the control
    /// period must divide the scan period, as it does on every night the
    /// wing runs (routine nights take the default's periods).
    #[test]
    fn the_robot_sensors_fall_on_the_wing_s_control_ticks() {
        let c = WingConfig::default();
        let s = vigil_world::robot_sensors::SensorTicks::new(c.dt, c.apt_frame_dt).expect("the wing's schedule");
        let ctrl = vigil_core::tick::period_ticks(c.control_dt as f64, c.dt as f64).expect("a whole control period");
        assert!(s.scan_every.is_multiple_of(ctrl), "scans every {} ticks, control every {ctrl}", s.scan_every);
        let r = WingConfig::routine(1, 1, site::calendar(site::SHOWCASE_EVENING).unwrap());
        assert_eq!((r.dt, r.control_dt, r.apt_frame_dt), (c.dt, c.control_dt, c.apt_frame_dt));
    }

    /// The QNX closed loop gives one apartment's product to the node
    /// processes, with the model at the node's own path, and runs every other
    /// apartment's here: a product in this process (a LocalBus, the slot's too)
    /// is never sent the node's path, so the home builds on a host without it.
    #[test]
    fn a_product_in_this_process_never_gets_the_nodes_model_path() {
        let on_node = PathBuf::from("/data/vigil/vigilnet_int8.onnx");
        assert!(!on_node.exists(), "the node's path is not on this host");
        let cfg = WingConfig { duration_s: 1.0, perception_model_on_node: Some(on_node), ..WingConfig::default() };
        let sim = WingSim::with_bus_for(cfg, 1, Box::new(LocalBus::default()));
        assert_eq!(sim.apts.len(), layout::build().slots.len(), "every apartment's room node configured its model");
    }

    #[test]
    fn a_short_night_gives_the_wing_and_every_apartment_from_one_run() {
        let cfg = WingConfig { duration_s: 4.0, ..WingConfig::default() };
        let run = WingSim::new(cfg).run();
        let rec = &run.wing;
        assert_eq!(rec.apartments.len(), 8);
        assert_eq!(rec.frames.len(), 8);
        assert!(rec.meta.posture_source.contains("camera perception"));
        // The model the run used, by its digest.
        let model = std::fs::read(vigil_world::world::default_perception_model()).unwrap();
        let sha = crate::output::sha256_hex(&model);
        assert!(rec.meta.posture_source.contains(&format!("(sha256 {}…)", &sha[..16])), "{}", rec.meta.posture_source);
        assert_eq!(rec.meta.calendar, Some(site::calendar(site::SHOWCASE_EVENING).unwrap()));
        let first = &rec.frames[0];
        assert_eq!(first.robots.len(), 8);
        assert_eq!(first.people.len(), 8 + 2);
        assert_eq!(run.apartments.len(), 8);
        for ((apt, perception), info) in run.apartments.iter().zip(&rec.apartments) {
            assert_eq!(apt.meta.id, format!("wing_night_{}", info.id));
            assert_eq!(apt.meta.calendar, rec.meta.calendar, "every apartment recording is dated as the wing");
            assert_eq!(apt.meta.apartment.as_ref().map(|a| a.id.as_str()), Some(info.id.as_str()));
            // Only the layout record carries care places, never a run.
            assert!(info.places.is_none(), "{}: a run's apartment carries care places", info.id);
            assert_eq!(apt.frames.len(), 40, "10 Hz over 4 s");
            assert_eq!(apt.residents.len(), 1);
            assert_eq!(apt.residents[0].id, info.resident_id);
            assert!(apt.devices.iter().any(|d| d.id == info.robot_id));
            assert!(apt.devices.iter().any(|d| d.id == info.ceiling_node_id));
            assert!(apt.sensors.iter().all(|s| s.device == info.robot_id || s.device == info.ceiling_node_id));
            // The resident is in bed at 02:00, so inside the apartment, and seen by its camera.
            assert!(apt.frames[0].people.iter().any(|p| p.id == info.resident_id));
            assert_eq!(perception.recording, apt.meta.id);
            assert_eq!(perception.frames.len(), 20, "5 Hz camera over 4 s");
        }
        assert_eq!(run.logs.apartments.len(), 8);
        assert!(run.logs.apartments.iter().all(|l| l.truth.asleep.first().is_some_and(|f| f.on)));
        let json = serde_json::to_string(rec).unwrap();
        let back: WingRecording = serde_json::from_str(&json).unwrap();
        assert_eq!(&back, rec);
    }

    /// The home's camera batch renders every apartment exactly as rendering
    /// that apartment alone (on the backend this process uses), and each
    /// apartment from its own scene.
    #[test]
    fn a_camera_batch_renders_every_apartment_as_rendering_it_alone() {
        let mut sim = WingSim::new(WingConfig { duration_s: 1.0, ..WingConfig::default() });
        sim.step_people(0.0);
        let nows = WingSim::nows(&sim.apts, &sim.wing, &sim.residents, &sim.team);
        let scenes: Vec<_> = sim.apts.iter_mut().zip(&nows).map(|(a, now)| a.world.camera_scene(0.0, now)).collect();
        let cams: Vec<_> = sim.apts.iter().zip(&scenes).map(|(a, s)| (&a.world, s)).collect();
        let batch = vigil_world::render_cameras(&cams);
        assert_eq!(batch.len(), cams.len());
        let bits = |img: &vigil_world::CameraImage| -> Vec<(u32, u32, u32, u8)> {
            img.px.iter().map(|p| (p.signal_e.to_bits(), p.moon_e.to_bits(), p.range_m.to_bits(), p.class)).collect()
        };
        for (k, cam) in cams.iter().enumerate() {
            let alone = vigil_world::render_cameras(std::slice::from_ref(cam)).pop().unwrap();
            assert!(bits(&batch[k]) == bits(&alone), "apartment {k}: batched render differs from its own render");
        }
        assert!(batch.windows(2).all(|w| bits(&w[0]) != bits(&w[1])), "each apartment renders its own scene");
    }

    /// #79 on a routine night (the evening's chairs, bedtime, the night's
    /// get-ups, the morning), the residents and their walkers' starts built
    /// as a run builds them, each walker following its resident's hands
    /// (`aid::TestWalker`, the World's rule):
    /// - the pelvis never moves faster than the resident walks, every 0.01 s;
    /// - a walker is slid only seated, gripped only up and then on its grip
    ///   pose (the night check's precondition), and never moves let go;
    /// - every walker user walks with it;
    /// - the walks keep the pass rule (`walks::pass_rule`: the walker's box
    ///   and the body's disc at most 1 cm into anything, every step).
    ///
    /// It also counts the walks planned during the night (the floor plan's,
    /// planned once per run, aside) and their on-CPU time.
    #[test]
    fn the_pelvis_never_outpaces_walking_and_walkers_follow_the_hands_on_a_routine_night() {
        use crate::aid::{self, Hands};
        use crate::walks::pass_rule::Audit;
        use vigil_core::state::PersonState as S;
        let wing = layout::build();
        let cfg = WingConfig::routine(vigil_day::DEFAULT_SEED, 0, site::calendar("2026-11-20").unwrap());
        let (plans, mut residents, starts) = residents_for(&cfg, &wing, &FloorPlan::new(&wing.apartment));
        let dt = 0.01;
        let per_resident: Vec<(Vec<f64>, Vec<String>, usize)> = residents.par_iter_mut().zip(plans.par_iter()).zip(starts.par_iter()).enumerate().map(|(i, ((r, plan), start))| {
            let (number, speed) = (plan.profile.number, plan.profile.walk_speed_m_s);
            let uses_aid = plan.profile.uses_walking_aid;
            let mut nav = PeopleNav::of(&wing);
            let mut audit = Audit::of(&wing.layout);
            let mut walker = start.filter(|_| uses_aid).map(|w| aid::TestWalker::at(wing.slots[i].placement.pose_to_wing(w)));
            let (mut prev, mut walked_with_it, mut was_grip) = (r.pos, false, false);
            for k in 0..(routine::NIGHT_S as f32 / dt) as usize {
                let t = k as f32 * dt;
                let ctx = crate::resident::ResidentCtx { walker: walker.as_ref().map(|w| w.w), ..Default::default() };
                r.step(t, dt, ctx, &mut nav);
                audit.step(&|| format!("resident {number} at {t:.2} s"), r, walker.as_ref().map(|w| w.w), None);
                let d = vigil_nav::geom::dist(prev, r.pos);
                assert!(d <= crate::motion::step_bound_m(speed, dt), "resident {number} at {t:.2} s: the pelvis moves {d:.4} m in one step ({:?})", r.state);
                prev = r.pos;
                if let Some(w) = walker.as_mut() {
                    let before = w.w;
                    w.step(r.hands, r.pos, r.yaw, speed, dt);
                    match r.hands {
                        Hands::Slide(_) => assert!(matches!(r.state, S::SittingOnBedEdge | S::SittingInChair), "resident {number} at {t:.2} s: a slide while {:?}", r.state),
                        Hands::Grip => {
                            assert!(matches!(r.state, S::Standing | S::WalkingWithAid), "resident {number} at {t:.2} s: a grip while {:?}", r.state);
                            if was_grip {
                                assert!(aid::at(w.w, aid::grip_pose(r.pos, r.yaw)), "resident {number} at {t:.2} s: gripped, off the grip pose: {:?}", w.w);
                            }
                        }
                        Hands::Off => assert_eq!(before, w.w, "resident {number} at {t:.2} s: let go, it moved"),
                    }
                    was_grip = r.hands == Hands::Grip;
                    walked_with_it |= r.state == S::WalkingWithAid;
                }
            }
            // The night held the changes the rules are about.
            for s in [S::SittingOnBedEdge, S::Standing, S::LyingInBed] {
                assert!(r.transitions.iter().any(|(_, x)| *x == s), "resident {number}: no {s:?} all night");
            }
            assert!(!uses_aid || walked_with_it, "resident {number} never walked with their walker");
            eprintln!("resident {number}: {}", audit.line());
            let walks = r.transitions.iter().filter(|(_, s)| matches!(s, S::Walking | S::WalkingWithAid)).count();
            (nav.plan_cpu_s, audit.faults(), walks)
        }).collect();
        let faults: Vec<&String> = per_resident.iter().flat_map(|r| &r.1).collect();
        assert!(faults.is_empty(), "N-05 on the routine night: {faults:#?}");
        let mut cpu: Vec<f64> = per_resident.iter().flat_map(|r| r.0.iter().copied()).collect();
        cpu.sort_by(|a, b| a.total_cmp(b));
        let pct = |p: f64| cpu.get(((cpu.len().max(1) - 1) as f64 * p).round() as usize).map_or(0.0, |s| s * 1e3);
        let walks: usize = per_resident.iter().map(|r| r.2).sum();
        eprintln!("{walks} walks in the wing's night; walks planned during it (the floor plan's aside): {}; on-CPU ms p50 {:.2} p99 {:.2} max {:.2}", cpu.len(), pct(0.5), pct(0.99), pct(1.0));
    }

    #[test]
    fn a_routine_night_starts_at_19_with_residents_up_and_keeps_only_logs() {
        let evening = site::calendar("2026-11-20").unwrap();
        let cfg = WingConfig { duration_s: 2.0, ..WingConfig::routine(vigil_day::DEFAULT_SEED, 0, evening.clone()) };
        assert_eq!(cfg.start_clock_s, 19.0 * 3600.0);
        let run = WingSim::new(cfg).run();
        assert!(run.wing.frames.is_empty(), "no overview frames at log detail");
        assert!(run.apartments.iter().all(|(r, p)| r.frames.is_empty() && p.frames.is_empty()));
        assert_eq!(WingConfig::routine(vigil_day::DEFAULT_SEED, 0, evening.clone()).run_id(), "wing_routine_n00");
        assert_eq!(run.logs.calendar.as_ref(), Some(&evening), "the night log is dated");
        assert_eq!(run.wing.meta.calendar.as_ref(), Some(&evening));
        assert_eq!(evening.wall_time(run.logs.start_clock_s as f64, 0.0).unwrap(), "2026-11-20T19:00:00.000");
        assert_eq!(run.logs.run_id, "wing_routine_d00_1900_2s", "a shortened window is named as a window");
        for l in &run.logs.apartments {
            assert!(l.truth.asleep.first().is_some_and(|f| !f.on), "{}: awake at 19:00", l.apartment_id);
            assert!(l.truth.in_apartment.first().is_some_and(|f| f.on));
            // The room node's own insights over the run, named by the run's one date
            // and spanning the run on the night clock.
            let s = &l.insights.as_ref().expect("every room node reports its insights").summary;
            assert_eq!((s.night.as_str(), s.apartment_id.as_str()), (evening.date.as_str(), l.apartment_id.as_str()));
            assert_eq!((s.window_start_s, s.window_end_s), (19.0 * 3600.0, 19.0 * 3600.0 + 2.0));
        }
    }

    /// The reference takes the resident where they truly are, in the site
    /// frame (`after_care`), as the provisioned plan's exit zones are; the
    /// coverage its door alerts are scored by (`World::exits_seen`) is in
    /// the same frame. The showcase night run on B48's first cut (2026-11-20)
    /// stopped in `summaries` on apartment 6's wanderer leaving by the entry
    /// door, its site-frame position held to the apartment-frame exits;
    /// apartment 1's identity placement cannot show it. Here every
    /// apartment's resident stands at each of its exits past the dwell,
    /// leaves, and comes back to bed, through `after_care` at the care rate.
    /// No node raised anything, so `summaries` scores every door alert
    /// through `not_detectable`: it is the exit's, not detectable and naming
    /// that exit exactly when no installed node sees it. The coverage's zones
    /// are the provisioned plan's exit zones bit for bit, with the layout's
    /// door ids, and apartment 1 scores as it did with the layout's
    /// apartment-frame zones. A commissioning home, as every World that runs
    /// before phase C's re-measure must be (#139): the reference and the
    /// coverage do not read the place bounds.
    #[test]
    fn every_apartments_door_alerts_are_scored_by_the_exits_its_rule_ran_on() {
        use vigil_core::state::PersonState as S;
        let cfg = WingConfig { duration_s: 1.0, commissioning: true, ..WingConfig::default() };
        let dt = cfg.care_dt;
        let mut sim = WingSim::new(cfg);
        let n = sim.apts.len();
        let door = |k: EventKind| matches!(k, EventKind::AtApartmentDoor | EventKind::LeftApartment);
        // Each apartment's exits (the layout's) and its bed side, in its own frame;
        // placed in the wing where used.
        let local: Vec<(Vec<Zone>, [f32; 2])> = sim
            .apts
            .iter()
            .map(|a| (vigil_world::world::exit_zones(a.world.apartment()), a.world.apartment().places.standing_at_bed))
            .collect();
        let exits = local[0].0.len();
        assert!(exits >= 2 && local.iter().all(|(e, _)| e.len() == exits), "every apartment has the entry and patio exits");
        let centre = |z: &Zone| {
            let k = z.polygon.len() as f32;
            [z.polygon.iter().map(|p| p[0]).sum::<f32>() / k, z.polygon.iter().map(|p| p[1]).sum::<f32>() / k]
        };
        for (zones, bed) in &local {
            assert!(zones.iter().all(|z| vigil_care::door::inside(centre(z), &z.polygon) && !vigil_care::door::inside(*bed, &z.polygon)));
        }
        let most = |f: fn(&vigil_nodes::msg::CarePlanMsg) -> f32| sim.apts.iter().map(|a| f(a.world.provisioned_plan())).fold(0.0, f32::max);
        let (dwell_s, debounce_s) = (most(|p| p.exit_dwell_s), most(|p| p.debounce_s));
        let ticks = |s: f32| (s / dt).ceil() as usize;
        let (at_door, gone, back) = (ticks(dwell_s + 3.0), ticks(debounce_s + 3.0), ticks(debounce_s + 3.0));
        let mut tick = 0usize;
        for e in 0..exits {
            // At the exit, then out of every apartment, then back at the bed.
            for (phase, steps) in [(0, at_door), (1, gone), (2, back)] {
                for _ in 0..steps {
                    for i in 0..n {
                        let (zones, bed) = &local[i];
                        let r = &mut sim.residents[i];
                        r.state = S::Standing;
                        r.pos = match phase {
                            0 => sim.apts[i].placement.to_wing(centre(&zones[e])),
                            1 => [-100.0, -100.0],
                            _ => sim.apts[i].placement.to_wing(*bed),
                        };
                    }
                    sim.after_care(tick as f32 * dt, vec![Vec::new(); n]);
                    tick += 1;
                }
            }
        }
        // Apartment 1, scored as `summaries` scores it, printed for the record.
        let a1 = &sim.apts[0];
        let a1_events: Vec<&CareEvent> = a1.world.events().iter().collect();
        let a1_node = a1.world.setup().node_id();
        let (a1_scores, _) = scoring::score(&sim.references[0].alerts, &a1_events, &a1_node, &scoring::Coverage::of(a1.world.exits_seen()));
        println!("apt-1 detection: {}", serde_json::to_string(&a1_scores).unwrap());
        let summaries = sim.summaries();
        assert_eq!(summaries.len(), n);
        for (i, (a, s)) in sim.apts.iter().zip(&summaries).enumerate() {
            let seen = a.world.exits_seen();
            let ids: Vec<&str> = seen.iter().map(|(z, _)| z.id.as_str()).collect();
            let layout_ids: Vec<&str> = local[i].0.iter().map(|z| z.id.as_str()).collect();
            assert_eq!(ids, layout_ids, "{}: the coverage keeps the layout's door ids", a.id);
            let bits = |v: Vec<&Vec<[f32; 2]>>| v.iter().map(|p| p.iter().map(|q| [q[0].to_bits(), q[1].to_bits()]).collect::<Vec<_>>()).collect::<Vec<_>>();
            assert_eq!(
                bits(seen.iter().map(|(z, _)| &z.polygon).collect()),
                bits(a.world.provisioned_plan().exit_zones.iter().collect()),
                "{}: the coverage's exit zones are the provisioned plan's, bit for bit",
                a.id
            );
            let doors: Vec<&DetectionScore> = s.detection.iter().filter(|d| door(d.kind)).collect();
            let kinds: Vec<EventKind> = doors.iter().map(|d| d.kind).collect();
            let expected: Vec<EventKind> = (0..exits).flat_map(|_| [EventKind::AtApartmentDoor, EventKind::LeftApartment]).collect();
            assert_eq!(kinds, expected, "{}: a dwell and a leave at each exit", a.id);
            for (k, d) in doors.iter().enumerate() {
                let (zone, sees) = &seen[k / 2];
                assert_eq!(d.detected_t, None, "{}: no node raised anything", a.id);
                match &d.not_detectable {
                    None => assert!(*sees, "{}: {:?} at the unseen {} scored as a miss", a.id, d.kind, zone.id),
                    Some(why) => {
                        assert!(!*sees, "{}: {:?} at the seen {} scored as not detectable: {why}", a.id, d.kind, zone.id);
                        let named: Vec<&str> = ids.iter().copied().filter(|id| why.contains(&format!("of {id} "))).collect();
                        assert_eq!(named, [zone.id.as_str()], "{}: {why}", a.id);
                    }
                }
            }
        }
        assert!(summaries.iter().flat_map(|s| &s.detection).any(|d| d.not_detectable.is_some()), "an unseen exit (the entry door, N-01)");
        // Apartment 1 (identity placement, where the frames always agreed):
        // the same scores from the layout's own exit zones, its frame.
        assert!(a1.placement == vigil_world::site_frame::Placement::identity(), "apartment 1 is placed at the site's origin, unturned");
        let layout_frame =
            scoring::Coverage::of(local[0].0.iter().cloned().zip(a1.world.exits_seen().into_iter().map(|(_, seen)| seen)).collect());
        let (before, _) = scoring::score(&sim.references[0].alerts, &a1_events, &a1_node, &layout_frame);
        assert_eq!(summaries[0].detection, before, "apartment 1 scores as with its layout's zones");
        assert_eq!(summaries[0].detection, a1_scores);
    }
}

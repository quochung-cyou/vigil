//! N-20: what leaves the RCU carries no image. A census of every field the
//! RCU's four network writers send, and what each may hold.
//!
//! The writers: the site link (`SiteReq`, vigil-sitelink forwarder.rs), the
//! cloud uplink (`UplinkBatch` and `MapUpload`, vigil-uplink client.rs; its
//! bootstrap sends headers only), the site gateway's replies (`SiteRep`,
//! vigil-uplink site.rs) and the host gateway's replies (`HostRep`,
//! vigil-nodes gateway.rs). The E-Call modem's UART is the fifth way out, to
//! the radio; it carries only an acknowledgement and the receiver's radio
//! setting (the last test).
//!
//! What this proves:
//! - Every field of those types, recursively (and of the site map their
//!   `document` fields hold), is in tests/egress_census.txt with its kind and
//!   class, and the set is exact. The fixtures below are full literals, one or
//!   more per variant (every Option Some, every Vec non-empty), and a match
//!   with no wildcard per enum checks they cover every variant: a new field
//!   or variant does not compile until it has a fixture, and then fails here
//!   until the census lists it.
//! - No field is bytes or a sequence of u8, whatever its class, and no fixed
//!   array is longer than 16. A field named like an image (`image`, `frame`,
//!   `pixel`, `thumb`, …) fails until the census marks it `reviewed`.
//! - Every string keeps to its class: an id, a sha256, a nonce, a signature,
//!   free text of at most T bytes, or a site map parsed strictly
//!   (`SiteMap::parse_strict`) whose surfaces and occupancy decode to exactly
//!   their counts, in the product's own encoding. Every sequence keeps to its
//!   bound (census.rs `bound`). This holds for the fixtures, for the room
//!   node's real outbox stream (tests/site_outbox.rs), and for the committed
//!   recordings of the product's outputs (`corpus`), which the bounds were
//!   measured on.
//! - An event message longer than T is cut where the room node makes it
//!   (`CareRep::uplinks`, vigil_contract::event_message).
//!
//! What it does not prove:
//! - A socket opened outside the four writers: the census covers the types
//!   they write, not the code that opens connections. Today only
//!   vigil-sitelink's forwarder, vigil-uplink and vigil-nodes' gateway (with
//!   vigil-link under them) open network sockets in the RCU's crates (a grep
//!   for TCP, UDP and HTTP clients, 2026-11-15); nothing checks that it stays so.
//! - Free text at run time beyond the fixtures and the corpus. Only
//!   `Event.message` is bounded where it is made; another string (an error, a
//!   staff member's note echoed back) could be longer at run time than any
//!   value checked here. Numbers are not checked for meaning: a sequence within
//!   its bound could still be filled with anything.
//!
//! Changing the census: `VIGIL_BLESS_EGRESS=1 cargo test -p vigil-room --test egress`
//! rewrites tests/egress_census.txt from the fixtures, keeping every class and
//! review; a field with strings or sequences comes in as `?`, which fails
//! until it is classed by hand.

#[path = "egress/census.rs"]
mod census;

use census::{Census, Record};
use vigil_contract::{
    node_command_vector, ActivityEpoch, AlarmEpisode, CommandOutcome, DesignValue, DoorState, EpisodeKey, EpisodeRaise, EpisodeResolution,
    EpisodeResponse, EpochPlace, EventKind, Furniture, FurnitureKind, HomeNightLog, InputDigest, LightMode, MapSurfaces, MapUpload,
    MappedDoor, MappedFurniture, MappedPlaces, MappedRoom, MappedWall, MappedZone, MappingQuality, MeshRef, MobilitySummary, MoveMethod, NightSummary,
    NodeCommand, NodeCommandBody, OccupancyGrid, OccupancyState, Opening, OpeningKind, PerceivedObject, PerceivedPerson, PerceivedPosture,
    PerceptionFrame, PerceptionRecording, PerceptionSpec, PostFallChecks, ProposalStatus, Provenance, ProvenanceKind, Recording,
    RefusedAction, RegisteredSensor, ResidentActivity, ResidentStatusCard, RobotMode, RoomKind, RoomNodeInsights, SensorKind, Severity,
    SiteMap, SiteRegistration, SleepTimeline, StaffActionKind, TimelineSegment, Uplink, UplinkBatch, UplinkBody, Zone, ZoneKind,
    SITE_MAP_FORMAT, STAFF_APP, SURVEY_METHOD,
};
use vigil_core::state::{BreathingEstimate, BreathingFlag, PersonState, Role};
use vigil_core::time::{MonoS, Nanos};
use vigil_link::site::{SiteRep, SiteReq};
use vigil_nodes::msg::{
    AlertMsg, BandPsdMsg, CareRep, CeilingRep, CommissionState, DepthCheckMsg, EpisodeMsg, ErrandLegMsg, HostRep, LegStartMsg, PerceptionOut,
    PoseEstimateMsg, PoseMsg, RadarDspOut, RobotRep, TickRep,
};

const SHA: &str = "afb194527efa58dcccda418a5d7d10a08754b6879892c993c8c84da39d69ba30";
const NONCE: u64 = 0x9dc4_f49f_2254_d2cf;
const ROOM_NODE: &str = "VRN-D0001";
const ROBOT: &str = "VRB-D0001";

// ---- fixtures: full literals, every Option Some, every Vec non-empty ----------

fn provenance() -> Provenance {
    Provenance {
        kind: ProvenanceKind::MeasuredInSim,
        method: "vigil-insights 0.1.0 night summary (room node)".into(),
        inputs: vec![InputDigest { name: "perception/models/vigilnet2.onnx".into(), sha256: SHA.into() }],
        notes: vec!["2 epochs (0.0 h) not observed: the resident was outside the room node's camera view".into()],
    }
}

fn status_card() -> ResidentStatusCard {
    ResidentStatusCard {
        resident_id: "resident-1".into(),
        apartment_id: "apt-1".into(),
        night: "2026-11-11".into(),
        activity: ResidentActivity::Asleep,
        since_clock_s: 84_600.0,
        carer_present: false,
        breathing_bpm: Some(14.5),
        breathing_clock_s: Some(85_200.0),
        updated_clock_s: 85_230.0,
        provenance: provenance(),
    }
}

fn night_summary() -> NightSummary {
    NightSummary {
        resident_id: "resident-1".into(),
        apartment_id: "apt-1".into(),
        night: "2026-11-11".into(),
        window_start_s: 79_200.0,
        window_end_s: 111_600.0,
        coverage: 0.98,
        bedtime_s: Some(80_100.0),
        sleep_onset_s: Some(81_000.0),
        final_wake_s: Some(108_000.0),
        rise_s: Some(108_600.0),
        sleep_onset_latency_s: Some(900.0),
        sleep_period_s: 28_500.0,
        time_in_bed_s: 27_000.0,
        total_sleep_s: 24_000.0,
        waso_s: 3_000.0,
        efficiency: Some(0.84),
        wake_ups: 3,
        bed_exits: 2,
        bathroom_visits: 1,
        bathroom_s: 420.0,
        out_of_room_visits: 0,
        out_of_room_s: 0.0,
        breathing_samples: 400,
        breathing_median_bpm: Some(14.0),
        breathing_p10_bpm: Some(12.5),
        breathing_p90_bpm: Some(16.0),
        movement_per_hour: Some(4.0),
        not_observed_s: 60.0,
        mobility: MobilitySummary { walking_s: 120.0, walking_distance_m: 40.0, mean_walking_speed_m_s: 0.33, sit_to_stand_count: 4, uses_aid_fraction: 0.5 },
        provenance: provenance(),
        parameters: vec![DesignValue {
            name: "epochS".into(),
            value: 30.0,
            unit: "s".into(),
            kind: ProvenanceKind::Design,
            note: "scoring epoch of polysomnography and de Chazal et al. 2011".into(),
        }],
    }
}

fn timeline() -> SleepTimeline {
    SleepTimeline {
        resident_id: "resident-1".into(),
        night: "2026-11-11".into(),
        window_start_s: 79_200.0,
        window_end_s: 111_600.0,
        segments: vec![TimelineSegment { start_s: 79_200.0, end_s: 81_000.0, activity: ResidentActivity::AwakeInBed }],
        provenance: provenance(),
    }
}

fn post_fall() -> PostFallChecks {
    PostFallChecks {
        fracture_signs: false,
        spinal_injury_signs: false,
        moved: MoveMethod::StaffAssisted,
        medical_examination_by: "GP, Dr Zoë Adair".into(),
        head_injury_suspected: false,
    }
}

fn raise() -> EpisodeRaise {
    EpisodeRaise { t: MonoS::new(12.5), kind: EventKind::Fall, severity: Severity::Alarm }
}

fn response() -> EpisodeResponse {
    EpisodeResponse { t: MonoS::new(40.0), kind: EventKind::RobotArrived, source: ROBOT.into() }
}

fn refusal() -> RefusedAction {
    RefusedAction { t: MonoS::new(300.0), action: StaffActionKind::Resolve, by: Some("staff-1".into()), command_id: Some("apt-1/3/resolve/300000".into()), reason: PostFallChecks::MISSING.into() }
}

fn episode() -> AlarmEpisode {
    AlarmEpisode {
        id: 3,
        boot: 2,
        boot_nonce: NONCE,
        apartment_id: "apt-1".into(),
        resident_id: "resident-1".into(),
        source: ROOM_NODE.into(),
        opened_t: MonoS::new(12.5),
        raised: vec![raise()],
        headlines: vec![raise()],
        acknowledged_t: Some(MonoS::new(60.0)),
        acknowledged_by: Some("staff-1".into()),
        arrived_t: Some(MonoS::new(180.0)),
        arrived_by: Some("staff-1".into()),
        escalated_t: Some(MonoS::new(120.0)),
        resolved_t: Some(MonoS::new(400.0)),
        resolved_by: Some("staff-1".into()),
        resolution: Some(EpisodeResolution::Staff),
        responses: vec![response()],
        refused: vec![refusal()],
        post_fall: Some(post_fall()),
        applied_commands: vec!["apt-1/3/acknowledge/60000".into()],
    }
}

fn episode_msg() -> EpisodeMsg {
    EpisodeMsg {
        id: 3,
        boot: 2,
        boot_nonce: NONCE,
        opened_t: MonoS::new(12.5),
        raised: vec![raise()],
        headlines: vec![raise()],
        acknowledged_t: Some(MonoS::new(60.0)),
        acknowledged_by: Some("staff-1".into()),
        arrived_t: Some(MonoS::new(180.0)),
        arrived_by: Some("staff-1".into()),
        escalated_t: Some(MonoS::new(120.0)),
        resolved_t: Some(MonoS::new(400.0)),
        resolved_by: Some("staff-1".into()),
        resolution: Some(EpisodeResolution::Staff),
        responses: vec![response()],
        refused: vec![refusal()],
        post_fall: Some(post_fall()),
        applied_commands: vec!["apt-1/3/acknowledge/60000".into()],
        // The host gateway's replies carry it; the uplinked record (vigil_contract::AlarmEpisode) does not yet.
        call: Some(vigil_nodes::msg::EpisodeCallMsg { t: MonoS::new(12.5), kind: EventKind::Fall, assignment: vigil_nodes::msg::Assignment::NearestFree }),
    }
}

fn command() -> NodeCommand {
    NodeCommand {
        body: NodeCommandBody {
            id: "apt-1/3/resolve/5025000".into(),
            target: ROOM_NODE.into(),
            claim: 2,
            seq: 300,
            episode: EpisodeKey { boot: 2, nonce: NONCE, id: 3 },
            action: StaffActionKind::Resolve,
            post_fall: Some(post_fall()),
            actor: "account:7d0c5a4e-2f3b-4c1a-9e8d-6b5a4c3d2e1f".into(),
            issued_at_ms: 1_794_453_120_000,
            expires_at_ms: 1_794_454_020_000,
        },
        sig: node_command_vector::SIG_B64.into(),
    }
}

fn site_map() -> SiteMap {
    use OccupancyState::{Free, Occupied, Unknown};
    SiteMap {
        format: SITE_MAP_FORMAT.into(),
        space_id: "apt-1".into(),
        robot_id: ROBOT.into(),
        occupancy: OccupancyGrid::encode([-0.5, -0.5], 0.04, 3, 2, [Unknown, Unknown, Free, Free, Free, Occupied]),
        ceiling_height_m: Some(2.4),
        ceiling_lower_bound_m: Some(2.3),
        rooms: vec![MappedRoom { id: "bedroom".into(), kind: Some(RoomKind::Bedroom), polygon: vec![[0.0, 0.0], [3.6, 0.0], [3.6, 3.2], [0.0, 3.2]], area_m2: 11.5 }],
        walls: vec![MappedWall { id: "w-south".into(), a: [0.0, 0.0], b: [3.6, 0.0], thickness_m: 0.12, height_m: 2.4 }],
        doors: vec![MappedDoor {
            opening: Opening { id: "d-bath".into(), wall_id: "w-east".into(), kind: OpeningKind::Door, offset_m: 0.4, width_m: 0.85, sill_m: 0.0, height_m: 2.04, leaf: None },
            state: DoorState::Open,
            centre: [3.6, 0.8],
            connects: vec!["bedroom".into(), "bathroom".into()],
            height_measured: false,
        }],
        furniture: vec![MappedFurniture {
            item: Furniture { id: "bed".into(), kind: FurnitureKind::Bed, position: [1.0, 2.0], yaw_rad: 0.0, size_m: [0.9, 2.0, 0.55], movable: false },
            room_id: Some("bedroom".into()),
            kind_score: 0.9,
            alternative: Some(FurnitureKind::Sofa),
            height_measured: true,
        }],
        zones: vec![MappedZone {
            zone: Zone { id: "z-exit".into(), kind: ZoneKind::ApartmentExit, polygon: vec![[3.0, 0.0], [3.6, 0.0], [3.6, 0.6]] },
            status: ProposalStatus::Proposed,
            rule: "inside the entry door, 0.6 m deep".into(),
        }],
        places: MappedPlaces {
            dock: [0.0, 0.0, 0.0],
            bed_id: Some("bed".into()),
            standing_at_bed: Some([1.6, 2.0]),
            aid_bedside: Some([1.6, 2.6]),
            wait_point: Some([0.5, 0.5]),
            mattress_m: Some(0.55),
        },
        sensors: vec![RegisteredSensor {
            sensor_id: "cam".into(),
            device_id: ROOM_NODE.into(),
            kind: SensorKind::CeilingCamera,
            position: [3.4, 0.2, 2.36],
            axis: [-0.6, 0.6, -0.53],
            right: [-0.71, -0.71, 0.0],
            down: [-0.37, 0.37, 0.85],
            method: SURVEY_METHOD.into(),
            residual: 2.0,
            residual_unit: "cm".into(),
            observations: 1,
        }],
        registration: Some(SiteRegistration { site_plan_id: "plan-1".into(), map_to_site: [3.0, -1.0, 1.57], method: "doors and walls matched to the plan".into(), residual_m: 0.03 }),
        mesh: Some(MeshRef { file: "apt-1.mesh.glb".into(), sha256: SHA.into(), vertices: 1_000, triangles: 1_900, voxel_m: 0.02 }),
        quality: MappingQuality { outcome: "Complete".into(), duration_s: 600.0, distance_m: 40.0, keyframes: 300, loop_closures: 2, odometry_fallbacks: 0, free_m2: 30.0, back_on_dock: true },
        surfaces: MapSurfaces::encode(&[[1.0, 2.0], [-0.5, 0.25]], 0.02, 0.005).unwrap(),
    }
}

fn uplink(seq: u64, body: UplinkBody) -> Uplink {
    Uplink { seq, source: ROOM_NODE.into(), device_t: MonoS::new(12.5), at_unix_ms: 1_794_453_120_000, body }
}

fn spec() -> PerceptionSpec {
    PerceptionSpec {
        model: "VigilNet2 INT8 (static PTQ, QDQ, per-channel weights)".into(),
        input_size: [320, 192],
        rate_hz: 5.0,
        int8: true,
        params: 808_767,
        macs: 660_357_120,
        classes: vigil_perception::spec::SEG_CLASSES_V2.iter().map(|s| s.to_string()).collect(),
        keypoints: vigil_perception::spec::KEYPOINTS.iter().map(|s| s.to_string()).collect(),
        runtime: "tract-onnx 0.23 (pure Rust, CPU, single thread)".into(),
        model_sha256: Some(SHA.into()),
    }
}

fn object() -> PerceivedObject {
    PerceivedObject { bbox_px: [180.0, 60.0, 200.0, 110.0], area_px: 600, position: Some([1.6, 2.6]), position_error_m: Some(0.1) }
}

fn perception_out() -> PerceptionOut {
    PerceptionOut {
        frame: PerceptionFrame {
            t: 12.4,
            people: vec![PerceivedPerson {
                track_id: 1,
                role: Role::Resident,
                bbox_px: [100.0, 40.0, 160.0, 150.0],
                area_px: 3_200,
                keypoints: (0..vigil_perception::spec::KEYPOINTS.len()).map(|k| [100.0 + k as f32, 50.0, 0.9]).collect(),
                posture: PerceivedPosture::SittingOnBedEdge,
                posture_confidence: 0.8,
                position: Some([1.6, 2.0]),
                with_aid: false,
            }],
            walker: Some(object()),
            robot: Some(object()),
            resident_state: PersonState::SittingOnBedEdge,
            resident_confidence: 0.9,
            truth_state: Some(PersonState::SittingOnBedEdge),
        },
        aid_distance_m: Some(1.7),
        aid_distance_bound_m: Some(0.1),
        latency_ms: 38.0,
        resident_head_m: Some([2.3, 2.0]),
    }
}

fn radar_out() -> RadarDspOut {
    RadarDspOut {
        estimate: Some(BreathingEstimate {
            t: Nanos(60_000_000_000),
            rate_bpm: 14.5,
            quality: 8.0,
            distance_m: 2.1,
            echo_snr_db: 30.0,
            motion_snr_db: 12.0,
            flag: BreathingFlag::Ok,
        }),
        series_last: Some(0.0012),
        centre_distance_m: 2.1,
        psd: Some(BandPsdMsg { f0_hz: 0.1, df_hz: 0.0098, psd: vec![0.5, 1.5, 0.75] }),
    }
}

fn insights() -> RoomNodeInsights {
    RoomNodeInsights {
        epochs: vec![ActivityEpoch {
            start_s: 79_200.0,
            place: EpochPlace::InBed,
            frames: 150,
            movement: 3,
            carer: false,
            radar_motion: 1,
            breathing_bpm: Some(14.0),
            asleep: Some(true),
            walked_m: 0.0,
            walking_s: 0.0,
            aid_walking_s: 0.0,
            sit_to_stand: 0,
        }],
        summary: night_summary(),
        timeline: timeline(),
    }
}

fn alert() -> AlertMsg {
    AlertMsg { t: MonoS::new(12.5), kind: EventKind::Fall, severity: Severity::Alarm, message: "On the floor: possible fall".into(), state: Some(PersonState::LyingOnFloor) }
}

fn care_rep() -> CareRep {
    CareRep {
        alerts: vec![alert()],
        confirmed: Some(PersonState::LyingOnFloor),
        episodes: vec![episode_msg()],
        open_episode: Some(EpisodeKey { boot: 2, nonce: NONCE, id: 3 }),
        command: Some(CommandOutcome::Rejected { reason: PostFallChecks::MISSING.into() }),
        changed_episodes: vec![episode_msg()],
    }
}

fn tick() -> TickRep {
    TickRep {
        v_m_s: 0.3,
        omega_rad_s: 0.1,
        mode: RobotMode::Responding,
        neck_m: 0.4,
        head_pitch_rad: -0.2,
        light: LightMode::Attention,
        shutter_open: false,
        path: vec![[0.5, 0.5], [1.2, 1.6]],
        events: vec![(EventKind::RobotDispatched, Severity::Info, "Robot on its way to the resident".into())],
        radar_target: Some([1.6, 2.0]),
        depth_check: Some(DepthCheckMsg { t: 45.0, on_floor: Some(true), top_m: 0.31, length_m: 1.5, range_m: 0.8, frames: 3, staff_present: false }),
        leg_started: Some(LegStartMsg { leg: ErrandLegMsg::Fall, planned_m: 3.2 }),
    }
}

fn bodies() -> Vec<UplinkBody> {
    let result = |seq, outcome| UplinkBody::CommandResult { id: format!("apt-1/3/resolve/{seq}000"), seq, outcome };
    vec![
        UplinkBody::Event { kind: EventKind::AidOutOfReach, severity: Severity::Alert, message: "Walking aid 1.7 m (± 0.1 m) from the bed".into(), state: Some(PersonState::SittingOnBedEdge) },
        UplinkBody::Breathing { rate_bpm: 14.5, quality: 8.0, distance_m: 2.1 },
        UplinkBody::Robot { mode: RobotMode::Responding, light: LightMode::Attention, towing: false, shutter_open: Some(false), battery_pct: Some(81.0) },
        UplinkBody::Heartbeat { firmware: "0.1.0".into(), uptime_s: 3_600.0, os: "nto aarch64".into() },
        UplinkBody::StatusCard { card: status_card() },
        UplinkBody::NightReport { summary: night_summary(), timeline: timeline() },
        UplinkBody::Episode { episode: episode() },
        result(300, CommandOutcome::Applied),
        result(301, CommandOutcome::Rejected { reason: PostFallChecks::NO_EXAMINER.into() }),
        result(302, CommandOutcome::Stale { reason: "the command names an episode of an earlier boot".into() }),
    ]
}

fn map_document() -> String {
    serde_json::to_string(&site_map()).unwrap()
}

fn site_reqs() -> Vec<SiteReq> {
    vec![SiteReq::Uplink(uplink(1, bodies().remove(0))), SiteReq::Map { document: map_document() }, SiteReq::Commands]
}

fn site_reps() -> Vec<SiteRep> {
    vec![
        SiteRep::Stored { seq: 3 },
        SiteRep::Duplicate { seq: 3 },
        SiteRep::MapStored,
        SiteRep::Full,
        SiteRep::Retry("No space left on device (os error 28)".into()),
        SiteRep::Refused(format!("{ROBOT} may send only as itself, not as {ROOM_NODE}")),
        SiteRep::Commands { commands: vec![command()], cloud_ms: Some(1_794_453_180_000) },
    ]
}

fn ceiling_reps() -> Vec<CeilingRep> {
    vec![
        CeilingRep::Configured,
        CeilingRep::Radar(radar_out()),
        CeilingRep::PerceptionConfigured(Ok(spec())),
        CeilingRep::PerceptionConfigured(Err("/data/vigil/models/vigilnet2.onnx: No such file or directory (os error 2)".into())),
        CeilingRep::Camera(Ok(perception_out())),
        CeilingRep::Camera(Err("a camera frame before PerceptionConfigure".into())),
        CeilingRep::InsightsConfigured(Ok(())),
        CeilingRep::InsightsConfigured(Err("the night's window ends before it starts".into())),
        CeilingRep::InsightsAck,
        CeilingRep::InsightsStatus(Some(status_card())),
        CeilingRep::InsightsReport(Ok(insights())),
        CeilingRep::InsightsReport(Err("insights were not configured".into())),
    ]
}

fn robot_reps() -> Vec<RobotRep> {
    vec![
        RobotRep::Configured,
        RobotRep::Ack,
        RobotRep::Tick(tick()),
        RobotRep::Radar(radar_out()),
        RobotRep::Pose(PoseEstimateMsg { pose: PoseMsg { x: 1.2, y: 0.4, yaw: 0.3 }, quality: 0.9, scans_matched: 120, scans_odometry_only: 2, relocalisations: 1 }),
        RobotRep::Error("a request before Configure".into()),
        RobotRep::Commissioned(CommissionState::Applied { map_id: "4d2c0b1e-0000-4000-8000-000000000001".into(), version: 3 }),
        RobotRep::Commissioned(CommissionState::Pending),
        RobotRep::Commissioned(CommissionState::Refused("the dock lies within 0.327 m of a keep-out zone".into())),
    ]
}

fn host_reps() -> Vec<HostRep> {
    let (node_ns, ipc_ns) = (81_000, 12_000);
    let mut out: Vec<HostRep> = ceiling_reps().into_iter().map(|rep| HostRep::Ceiling { rep, node_ns, ipc_ns }).collect();
    out.push(HostRep::Care { rep: care_rep(), node_ns, ipc_ns });
    out.extend(robot_reps().into_iter().map(|rep| HostRep::Robot { rep, node_ns, ipc_ns }));
    out.extend([
        HostRep::IpcBench { results: vec![(vigil_nodes::names::CEILING.into(), vec![9_800, 10_200])] },
        HostRep::Pong { os: "nto aarch64".into() },
        HostRep::Batch(vec![HostRep::Fed, HostRep::Error("vigil-care: Connection refused (os error 111)".into())]),
        HostRep::Once { seq: 7, rep: Box::new(HostRep::Pong { os: "linux x86_64".into() }) },
        HostRep::Fed,
        HostRep::Error("nested Once".into()),
    ]);
    out
}

// ---- every variant has a fixture: one match per enum, no wildcard --------------

const UPLINK_BODY: [&str; 8] = ["Event", "Breathing", "Robot", "Heartbeat", "StatusCard", "NightReport", "Episode", "CommandResult"];
fn uplink_body(b: &UplinkBody) -> usize {
    match b {
        UplinkBody::Event { .. } => 0,
        UplinkBody::Breathing { .. } => 1,
        UplinkBody::Robot { .. } => 2,
        UplinkBody::Heartbeat { .. } => 3,
        UplinkBody::StatusCard { .. } => 4,
        UplinkBody::NightReport { .. } => 5,
        UplinkBody::Episode { .. } => 6,
        UplinkBody::CommandResult { .. } => 7,
    }
}

const COMMAND_OUTCOME: [&str; 3] = ["Applied", "Rejected", "Stale"];
fn command_outcome(b: &UplinkBody) -> Option<usize> {
    match b {
        UplinkBody::CommandResult { outcome, .. } => Some(match outcome {
            CommandOutcome::Applied => 0,
            CommandOutcome::Rejected { .. } => 1,
            CommandOutcome::Stale { .. } => 2,
        }),
        _ => None,
    }
}

const SITE_REQ: [&str; 3] = ["Uplink", "Map", "Commands"];
fn site_req(r: &SiteReq) -> usize {
    match r {
        SiteReq::Uplink(_) => 0,
        SiteReq::Map { .. } => 1,
        SiteReq::Commands => 2,
    }
}

const SITE_REP: [&str; 7] = ["Stored", "Duplicate", "MapStored", "Full", "Retry", "Refused", "Commands"];
fn site_rep(r: &SiteRep) -> usize {
    match r {
        SiteRep::Stored { .. } => 0,
        SiteRep::Duplicate { .. } => 1,
        SiteRep::MapStored => 2,
        SiteRep::Full => 3,
        SiteRep::Retry(_) => 4,
        SiteRep::Refused(_) => 5,
        SiteRep::Commands { .. } => 6,
    }
}

const HOST_REP: [&str; 9] = ["Ceiling", "Care", "Robot", "IpcBench", "Pong", "Batch", "Once", "Fed", "Error"];
fn host_rep(r: &HostRep) -> usize {
    match r {
        HostRep::Ceiling { .. } => 0,
        HostRep::Care { .. } => 1,
        HostRep::Robot { .. } => 2,
        HostRep::IpcBench { .. } => 3,
        HostRep::Pong { .. } => 4,
        HostRep::Batch(_) => 5,
        HostRep::Once { .. } => 6,
        HostRep::Fed => 7,
        HostRep::Error(_) => 8,
    }
}

/// With both arms of every Result.
const CEILING_REP: [&str; 12] = [
    "Configured",
    "Radar",
    "PerceptionConfigured(Ok)",
    "PerceptionConfigured(Err)",
    "Camera(Ok)",
    "Camera(Err)",
    "InsightsConfigured(Ok)",
    "InsightsConfigured(Err)",
    "InsightsAck",
    "InsightsStatus",
    "InsightsReport(Ok)",
    "InsightsReport(Err)",
];
fn ceiling_rep(r: &CeilingRep) -> usize {
    match r {
        CeilingRep::Configured => 0,
        CeilingRep::Radar(_) => 1,
        CeilingRep::PerceptionConfigured(Ok(_)) => 2,
        CeilingRep::PerceptionConfigured(Err(_)) => 3,
        CeilingRep::Camera(Ok(_)) => 4,
        CeilingRep::Camera(Err(_)) => 5,
        CeilingRep::InsightsConfigured(Ok(())) => 6,
        CeilingRep::InsightsConfigured(Err(_)) => 7,
        CeilingRep::InsightsAck => 8,
        CeilingRep::InsightsStatus(_) => 9,
        CeilingRep::InsightsReport(Ok(_)) => 10,
        CeilingRep::InsightsReport(Err(_)) => 11,
    }
}

const ROBOT_REP: [&str; 7] = ["Configured", "Ack", "Tick", "Radar", "Pose", "Error", "Commissioned"];
fn robot_rep(r: &RobotRep) -> usize {
    match r {
        RobotRep::Configured => 0,
        RobotRep::Ack => 1,
        RobotRep::Tick(_) => 2,
        RobotRep::Radar(_) => 3,
        RobotRep::Pose(_) => 4,
        RobotRep::Error(_) => 5,
        RobotRep::Commissioned(_) => 6,
    }
}

const COMMISSION_STATE: [&str; 3] = ["Applied", "Pending", "Refused"];
fn commission_state(r: &RobotRep) -> Option<usize> {
    match r {
        RobotRep::Commissioned(s) => Some(match s {
            CommissionState::Applied { .. } => 0,
            CommissionState::Pending => 1,
            CommissionState::Refused(_) => 2,
        }),
        _ => None,
    }
}

/// Every name of `names` has a fixture.
fn covers<T>(what: &str, names: &[&str], fixtures: &[T], index: impl Fn(&T) -> Option<usize>) {
    let seen: Vec<usize> = fixtures.iter().filter_map(index).collect();
    let missing: Vec<&str> = names.iter().enumerate().filter(|(i, _)| !seen.contains(i)).map(|(_, n)| *n).collect();
    assert!(missing.is_empty(), "{what}: no fixture for {missing:?}");
}

/// Everything the fixtures write, through the writers' own outer types.
fn fixture_record() -> Record {
    let mut rec = Record::default();
    let uplinks: Vec<Uplink> = bodies().into_iter().zip(1..).map(|(b, seq)| uplink(seq, b)).collect();
    rec.add(&UplinkBatch { messages: uplinks.clone() });
    rec.add(&MapUpload { source: ROBOT.into(), document: map_document() });
    for u in uplinks {
        rec.add(&SiteReq::Uplink(u));
    }
    site_reqs().iter().for_each(|r| rec.add(r));
    site_reps().iter().for_each(|r| rec.add(r));
    host_reps().iter().for_each(|r| rec.add(r));
    rec
}

#[test]
fn every_field_that_leaves_the_rcu_is_in_the_census_with_its_class() {
    covers("UplinkBody", &UPLINK_BODY, &bodies(), |b| Some(uplink_body(b)));
    covers("CommandOutcome", &COMMAND_OUTCOME, &bodies(), command_outcome);
    covers("SiteReq", &SITE_REQ, &site_reqs(), |r| Some(site_req(r)));
    covers("SiteRep", &SITE_REP, &site_reps(), |r| Some(site_rep(r)));
    covers("HostRep", &HOST_REP, &host_reps(), |r| Some(host_rep(r)));
    covers("CeilingRep", &CEILING_REP, &ceiling_reps(), |r| Some(ceiling_rep(r)));
    covers("RobotRep", &ROBOT_REP, &robot_reps(), |r| Some(robot_rep(r)));
    covers("CommissionState", &COMMISSION_STATE, &robot_reps(), commission_state);

    let rec = fixture_record();
    let mut census = Census::read();
    if std::env::var(census::BLESS_ENV).as_deref() == Ok("1") {
        census = census.blessed(&rec);
        std::fs::write(census::census_path(), census.text()).unwrap();
        eprintln!("{}=1: rewrote {} ({} fields)", census::BLESS_ENV, census::census_path().display(), census.lines.len());
    }
    let problems = census::problems(&rec, &census, true);
    assert!(
        problems.is_empty(),
        "the egress census (tests/egress_census.txt) and what the RCU sends differ:\n  {}\n\
         A deliberate change: {}=1 cargo test -p vigil-room --test egress, then class every `?` by hand.",
        problems.join("\n  "),
        census::BLESS_ENV
    );
}

// ---- the corpus: the committed recordings of the product's outputs ----------------

/// The committed recordings whose product outputs the census is checked on, and
/// its bounds were measured on (2026-11-15): the room nodes' care events and
/// alarm episodes, the robot's mission state and events, and the radar's
/// breathing spectra of every committed recording (the home night's apartments,
/// the HIL's night, and the QNX closed-loop run on and off QNX).
const RECORDINGS: [&str; 8] = [
    "fixtures/recordings/wing_night_apt-1.json.gz",
    "fixtures/recordings/wing_night_apt-3.json.gz",
    "fixtures/recordings/wing_night_apt-4.json.gz",
    "fixtures/recordings/wing_night_apt-5.json.gz",
    "fixtures/recordings/wing_night_apt-6.json.gz",
    "fixtures/recordings/hil/night_bed_exit.json.gz",
    "docs/results/qnx/closed_loop_local.json.gz",
    "docs/results/qnx/closed_loop_qnx.json.gz",
];
/// Their camera perception (the spec and every frame), as the ceiling node replies it.
const PERCEPTION: [&str; 4] = [
    "fixtures/recordings/wing_night_apt-1_perception.json.gz",
    "fixtures/recordings/hil/night_bed_exit_perception.json.gz",
    "docs/results/qnx/closed_loop_local_perception.json.gz",
    "docs/results/qnx/closed_loop_qnx_perception.json.gz",
];
/// The home night's logs: the room nodes' own insights (the only committed
/// night summaries and timelines), with every apartment's events and episodes.
const NIGHT_LOG: &str = "web/public/recordings/wing_night_log.json.gz";

fn read<T: serde::de::DeserializeOwned>(rel: &str) -> T {
    let path = vigil_contract::fixtures::path(env!("CARGO_MANIFEST_DIR"), rel);
    let bytes = vigil_contract::fixtures::read_json_bytes(&path).unwrap();
    serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// An episode as the care node replies it: the record without the ids the recorder adds.
fn as_msg(e: &AlarmEpisode) -> EpisodeMsg {
    EpisodeMsg {
        id: e.id,
        boot: e.boot,
        boot_nonce: e.boot_nonce,
        opened_t: e.opened_t,
        raised: e.raised.clone(),
        headlines: e.headlines.clone(),
        acknowledged_t: e.acknowledged_t,
        acknowledged_by: e.acknowledged_by.clone(),
        arrived_t: e.arrived_t,
        arrived_by: e.arrived_by.clone(),
        escalated_t: e.escalated_t,
        resolved_t: e.resolved_t,
        resolved_by: e.resolved_by.clone(),
        resolution: e.resolution,
        responses: e.responses.clone(),
        refused: e.refused.clone(),
        post_fall: e.post_fall.clone(),
        applied_commands: e.applied_commands.clone(),
        // The uplinked record does not carry the call (the routing gap, ledger N-24).
        call: None,
    }
}

fn care(rep: CareRep) -> HostRep {
    HostRep::Care { rep, node_ns: 0, ipc_ns: 0 }
}

fn robot(tick: TickRep) -> HostRep {
    HostRep::Robot { rep: RobotRep::Tick(tick), node_ns: 0, ipc_ns: 0 }
}

fn ceiling(rep: CeilingRep) -> HostRep {
    HostRep::Ceiling { rep, node_ns: 0, ipc_ns: 0 }
}

/// What one apartment's night sent: its events (one care reply or robot tick
/// per source and time), its episodes (one by one, and all in one reply). The
/// staff app's events are the cloud's, not a device's. Returns the staff
/// commands its room node answered (applied or refused).
fn apartment(events: &[vigil_contract::CareEvent], episodes: &[AlarmEpisode], rec: &mut Record, uplinks: &mut Vec<Uplink>) -> usize {
    let mut groups: Vec<(&str, f32, Vec<&vigil_contract::CareEvent>)> = Vec::new();
    for e in events.iter().filter(|e| e.source != STAFF_APP) {
        let body = UplinkBody::Event { kind: e.kind, severity: e.severity, message: e.message.clone(), state: e.state };
        uplinks.push(Uplink { seq: uplinks.len() as u64 + 1, source: e.source.clone(), device_t: MonoS::from_f32(e.t), at_unix_ms: 0, body });
        match groups.last_mut() {
            Some((s, t, g)) if *s == e.source && *t == e.t => g.push(e),
            _ => groups.push((&e.source, e.t, vec![e])),
        }
    }
    for (source, _, group) in groups {
        if source.starts_with("robot") {
            let events = group.iter().map(|e| (e.kind, e.severity, e.message.clone())).collect();
            rec.add(&robot(TickRep { events, path: Vec::new(), ..tick() }));
        } else {
            let alerts = group.iter().map(|e| AlertMsg { t: MonoS::from_f32(e.t), kind: e.kind, severity: e.severity, message: e.message.clone(), state: e.state }).collect();
            rec.add(&care(CareRep { alerts, episodes: Vec::new(), changed_episodes: Vec::new(), ..care_rep() }));
        }
    }
    for e in episodes {
        uplinks.push(Uplink { seq: uplinks.len() as u64 + 1, source: e.source.clone(), device_t: e.opened_t, at_unix_ms: 0, body: UplinkBody::Episode { episode: e.clone() } });
    }
    rec.add(&care(CareRep { alerts: Vec::new(), episodes: episodes.iter().map(as_msg).collect(), changed_episodes: Vec::new(), ..care_rep() }));
    episodes.iter().map(|e| e.applied_commands.len() + e.refused.len()).sum()
}

/// The corpus as the RCU's writers would send it, and the most staff commands
/// one room node answered in a night.
fn corpus() -> (Record, usize) {
    let mut rec = Record::default();
    let mut uplinks: Vec<Uplink> = Vec::new();
    let mut commands = 0;
    for rel in RECORDINGS {
        let r: Recording = read(rel);
        commands = commands.max(apartment(&r.events, &r.episodes, &mut rec, &mut uplinks));
        // The robot's state at every change (the robot uplinks a change, not every frame).
        let mut last = None;
        for f in &r.frames {
            let s = &f.robot;
            let (mode, light, towing, shutter_open) = (s.mode, s.light, s.towing.is_some(), s.shutter_open);
            if last.replace((mode, light, towing, shutter_open, s.path.clone())) == Some((mode, light, towing, shutter_open, s.path.clone())) {
                continue;
            }
            let body = UplinkBody::Robot { mode, light, towing, shutter_open: Some(shutter_open), battery_pct: Some(s.battery_pct) };
            rec.add(&SiteReq::Uplink(Uplink { seq: 1, source: ROBOT.into(), device_t: MonoS::from_f32(f.t), at_unix_ms: 0, body }));
            rec.add(&robot(TickRep { mode, light, shutter_open, path: s.path.clone(), events: Vec::new(), ..tick() }));
        }
        for spectrum in r.radar_traces.iter().flat_map(|t| &t.spectra) {
            let psd = BandPsdMsg { f0_hz: spectrum.freq_hz0 as f64, df_hz: spectrum.df_hz as f64, psd: spectrum.psd.iter().map(|v| *v as f64).collect() };
            rec.add(&ceiling(CeilingRep::Radar(RadarDspOut { psd: Some(psd), ..radar_out() })));
        }
    }
    for rel in PERCEPTION {
        let run: PerceptionRecording = read(rel);
        rec.add(&ceiling(CeilingRep::PerceptionConfigured(Ok(run.spec))));
        // `latency_ms` is a measured time, which the census classes by kind
        // only; these recordings predate the timing file, so it is 0 here.
        for frame in run.frames {
            rec.add(&ceiling(CeilingRep::Camera(Ok(PerceptionOut { frame, aid_distance_m: None, aid_distance_bound_m: None, latency_ms: 0.0, resident_head_m: None }))));
        }
    }
    let log: HomeNightLog = read(NIGHT_LOG);
    for a in log.apartments {
        commands = commands.max(apartment(&a.events, &a.episodes, &mut rec, &mut uplinks));
        if let Some(insights) = a.insights {
            let body = UplinkBody::NightReport { summary: insights.summary.clone(), timeline: insights.timeline.clone() };
            uplinks.push(Uplink { seq: uplinks.len() as u64 + 1, source: ROOM_NODE.into(), device_t: MonoS::new(0.0), at_unix_ms: 0, body });
            rec.add(&ceiling(CeilingRep::InsightsReport(Ok(insights))));
        }
    }
    for batch in uplinks.chunks(census::bound("BATCH").unwrap()) {
        rec.add(&UplinkBatch { messages: batch.to_vec() });
    }
    for u in uplinks {
        rec.add(&SiteReq::Uplink(u));
    }
    (rec, commands)
}

/// Prints the longest value under each bound (`--nocapture`): what the [D] bounds were set from.
#[test]
fn the_committed_recordings_of_the_products_outputs_keep_to_the_census() {
    let (rec, commands) = corpus();
    census::check_stream("the committed recordings", &rec);
    println!("egress the committed recordings: COMMANDS longest {commands} (applied and refused per room node per night)");
    assert!(commands <= census::bound("COMMANDS").unwrap(), "{commands} staff commands for one room node in a night");
}

// ---- the census's own rules ----------------------------------------------------------

/// A type someone might add: an image's bytes, a fixed array of bytes, a
/// thumbnail as text, and a note far longer than T.
#[derive(serde::Serialize)]
struct Snapshot {
    thumbnail: String,
    raw: Vec<u8>,
    key: [u8; 4],
    grid: [[f32; 20]; 1],
    note: String,
}

#[test]
fn the_census_refuses_bytes_long_arrays_unreviewed_image_fields_and_long_text() {
    let mut rec = Record::default();
    rec.add(&Snapshot { thumbnail: "iVBORw0KGgo=".into(), raw: vec![1, 2], key: [0; 4], grid: [[0.0; 20]], note: "x".repeat(300) });
    let floats = vec!["f32"; 20].join(",");
    let text = |reviewed: &str| {
        format!(
            "Snapshot.thumbnail  str  text≤T{reviewed}\nSnapshot.raw  seq<u8>  seq≤PEOPLE\nSnapshot.key  tuple<u8,u8,u8,u8>  num\n\
             Snapshot.grid  tuple<tuple<{floats}>>  num\nSnapshot.note  str  text≤T\n"
        )
    };
    let census = Census::parse(&text("")).unwrap();
    let p = census::problems(&rec, &census, true).join("\n");
    for want in [
        "Snapshot.thumbnail: its name looks like an image",
        "Snapshot.raw: a sequence of u8",
        "Snapshot.key: a sequence of u8",
        "Snapshot.grid: a fixed array of 20",
        "Snapshot.note: 300 bytes",
    ] {
        assert!(p.contains(want), "{want:?} not in:\n{p}");
    }
    let reviewed = Census::parse(&text("  reviewed")).unwrap();
    assert!(!census::problems(&rec, &reviewed, true).join("\n").contains("looks like an image"), "a reviewed field passes");

    // A field not in the census, and one the census lists that nothing writes.
    let mut short = census.clone();
    short.lines.retain(|k, _| k.field != "note");
    short.lines.insert(census::Key::new("Snapshot", "-", "gone"), census.lines.values().next().unwrap().clone());
    let p = census::problems(&rec, &short, true).join("\n");
    assert!(p.contains("Snapshot.note: str leaves the device and is not in the census") && p.contains("Snapshot.gone: in the census but nothing writes it"), "{p}");

    // Bless keeps classes and reviews, and brings a new field in unclassed.
    let blessed = short.blessed(&rec);
    assert_eq!(blessed.lines[&census::Key::new("Snapshot", "-", "note")].class, "?");
    assert_eq!(blessed.lines[&census::Key::new("Snapshot", "-", "raw")].class, "seq≤PEOPLE");
    assert!(!blessed.lines.contains_key(&census::Key::new("Snapshot", "-", "gone")));
    assert_eq!(Census::parse(&blessed.text()).unwrap(), blessed, "the file reads back as written");
}

/// A map document with something beside the map, or blobs that hold more than
/// their counts say, is refused when it is recorded.
#[test]
fn the_census_refuses_a_map_with_an_extra_key_or_blobs_that_do_not_decode_exactly() {
    let errors = |doc: String| {
        let mut rec = Record::default();
        rec.add(&MapUpload { source: ROBOT.into(), document: doc });
        rec.errors.join("\n")
    };
    assert_eq!(errors(map_document()), "");
    let e = errors(map_document().replacen('{', r#"{"thumbnail":"iVBORw0KGgo=","#, 1));
    assert!(e.contains("/thumbnail"), "{e}");
    let mut map = site_map();
    map.surfaces.count += 1;
    assert!(errors(serde_json::to_string(&map).unwrap()).contains("surfaces"), "points past the count");
    let mut map = site_map();
    map.occupancy.cells = "u1,u1,f3,o1".into();
    assert!(map.occupancy.decode().is_ok(), "it decodes");
    assert!(errors(serde_json::to_string(&map).unwrap()).contains("occupancy"), "but not as the encoder writes it");
}

// ---- the free-text bound where the message is made ------------------------------------

/// The room node cuts an alert's message to `MAX_EVENT_MESSAGE_BYTES` at a
/// character boundary (an audio call's caller and purpose come from outside
/// the care rules): the event still goes, and keeps to the census.
#[test]
fn an_event_message_is_cut_to_its_bound_where_the_room_node_makes_it() {
    use vigil_contract::MAX_EVENT_MESSAGE_BYTES;
    let long = format!("Two-way audio open: {}, a call", "Zoë ".repeat(100));
    let short = "On the floor: possible fall".to_string();
    let rep = |message: &str| CareRep { alerts: vec![AlertMsg { message: message.into(), ..alert() }], changed_episodes: Vec::new(), ..care_rep() };
    let message = |m: &str| match &rep(m).uplinks(ROOM_NODE)[..] {
        [UplinkBody::Event { message, kind: EventKind::Fall, severity: Severity::Alarm, .. }] => message.clone(),
        other => panic!("{other:?}"),
    };
    let cut = message(&long);
    assert!(cut.len() <= MAX_EVENT_MESSAGE_BYTES && cut.len() > MAX_EVENT_MESSAGE_BYTES - 8, "{} bytes", cut.len());
    assert!(cut.ends_with('…') && long.starts_with(cut.trim_end_matches('…')), "{cut}");
    assert_eq!(message(&short), short, "a message that fits goes as it is");
    let mut rec = Record::default();
    rec.add(&UplinkBatch { messages: rep(&long).uplinks(ROOM_NODE).into_iter().map(|b| uplink(1, b)).collect() });
    census::check_stream("a cut event", &rec);
}

// ---- the fifth way out: the E-Call modem's UART ---------------------------------------

/// The RCU sends the E-Call modem two messages (vigil-ecall modem.rs `Bridge`,
/// whose only writers are `ack` and `radio`): an acknowledgement to transmit,
/// the receiver's 18-byte ack (the pendant's id, its counter and a carrier
/// correction, authenticated), and the receiver's radio setting (a carrier
/// correction in fractFreq steps and a receive filter). Both fit the longest
/// message the link frames (`MAX_MESSAGE`, 71 bytes). Every other message goes
/// from the modem to the RCU; the match below has no wildcard, so a new message
/// does not compile until it is placed.
#[test]
fn the_ecall_uart_carries_only_an_acknowledgement_and_the_radio_setting_within_its_framing_bound() {
    use vigil_ecall::calibration::RadioSetting;
    use vigil_ecall::frame::{Ack, ACK_BODY_BYTES};
    use vigil_ecall::modem::{Bridge, Deframer, Message, MAX_MESSAGE};
    let from_rcu = |m: &Message| match m {
        Message::TxAck { .. } | Message::Radio { .. } => true,
        Message::Hello { .. }
        | Message::RxFrame { .. }
        | Message::TxDone { .. }
        | Message::TxRefused { .. }
        | Message::RxFrameAfc { .. }
        | Message::RadioSet { .. } => false,
    };
    let ack = Ack { pendant: 0x1234_5678, counter: 42, correction: -3 }.encode(&[7; 16]);
    let mut bridge = Bridge::new();
    let mut wire = bridge.ack(1_000, ack.clone());
    wire.extend(bridge.radio(RadioSetting { correction_steps: -120, rx_bw: 0 }));
    let got = Deframer::new().push(&wire);
    let [Ok(tx @ Message::TxAck { body, .. }), Ok(radio @ Message::Radio { correction_steps: -120, rx_bw: 0 })] = &got[..] else {
        panic!("{got:?}")
    };
    assert!(from_rcu(tx) && from_rcu(radio));
    assert_eq!((body, body.len()), (&ack, ACK_BODY_BYTES));
    // The deframer refuses a message longer than MAX_MESSAGE (TooLong), so both decoding shows they fit.
    assert!(1 + 1 + 4 + body.len() <= MAX_MESSAGE, "type, tag, time and the ack fit the link's longest message");
}

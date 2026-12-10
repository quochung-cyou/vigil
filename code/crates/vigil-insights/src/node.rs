//! The room node's insights: fed every perception frame and breathing
//! estimate as they happen; answers the live status card; at the end
//! of the night returns the epochs, the summary and the timeline (all that
//! leaves the device). Bounded work per input; memory is one record per
//! 30 s epoch (2,160 for the default 18 h window).

use crate::clock::NightWindow;
use crate::epoch::{EpochBuilder, EpochConfig, EpochFeatures};
use crate::night::{self, NightConfig, NightMeta};
use crate::sleep::SleepModel;
use vigil_contract::{
    ActivityEpoch, DesignValue, EpochPlace, InputDigest, NightSummary, PerceptionFrame, Provenance,
    ProvenanceKind, ResidentActivity, ResidentStatusCard, SleepTimeline, Zone,
};
use vigil_core::state::{BreathingFlag, Role};

/// Everything the node needs for a night.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct NodeSetup {
    pub meta: NightMeta,
    pub epoch: EpochConfig,
    pub night: NightConfig,
    /// The frozen sleep model; None until one is fitted (sleep is then not scored).
    pub model: Option<SleepModel>,
    /// The apartment's confirmed zones (site map).
    pub zones: Vec<Zone>,
    /// Files and models behind the inputs (perception model, sleep model, logs).
    pub inputs: Vec<InputDigest>,
    /// What the inputs rest on in this run (e.g. simulated carers).
    pub notes: Vec<String>,
}

/// One finished night.
#[derive(Clone, Debug)]
pub struct NightReport {
    pub epochs: Vec<ActivityEpoch>,
    pub summary: NightSummary,
    pub timeline: SleepTimeline,
}

#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct NodeInsights {
    setup: NodeSetup,
    builder: EpochBuilder,
    /// Status: current activity and since when.
    activity: ResidentActivity,
    since_s: f64,
    updated_s: f64,
    /// Last camera frame with staff in it.
    carer_seen_s: Option<f64>,
    breathing: Option<(f64, f32)>,
}

/// A breathing estimate older than this does not show on the card, s [D].
const BREATHING_FRESH_S: f64 = 300.0;
/// Staff count as present until this long after the camera last saw them,
/// s [D]: the tracker loses a carer for a few frames when they bend over
/// the resident or stand at the image edge (replay of the earlier showcase
/// night, fixtures/recordings/hil/night_bed_exit.json.gz: the presence flag
/// toggled frame to frame without a hold).
const CARER_HOLD_S: f64 = 10.0;

impl NodeInsights {
    pub fn new(setup: NodeSetup) -> Result<Self, String> {
        if let Some(m) = &setup.model {
            m.validate()?;
        }
        let builder = EpochBuilder::new(setup.epoch.clone(), setup.meta.window, &setup.zones);
        Ok(NodeInsights {
            setup,
            builder,
            activity: ResidentActivity::NoData,
            since_s: 0.0,
            updated_s: 0.0,
            carer_seen_s: None,
            breathing: None,
        })
    }

    pub fn window(&self) -> NightWindow {
        self.setup.meta.window
    }

    pub fn provenance(&self, method: &str) -> Provenance {
        Provenance {
            kind: ProvenanceKind::MeasuredInSim,
            method: format!("vigil-insights {} {method}", env!("CARGO_PKG_VERSION")),
            inputs: self.setup.inputs.clone(),
            notes: self.setup.notes.clone(),
        }
    }

    /// The constants behind the epochs and the sleep scoring.
    pub fn parameters(&self) -> Vec<DesignValue> {
        let c = &self.setup.epoch;
        let v = |name: &str, value: f64, unit: &str, kind, note: &str| DesignValue {
            name: name.into(),
            value: value as f32,
            unit: unit.into(),
            kind,
            note: note.into(),
        };
        let mut p = vec![
            v("windowStart", self.window().start_s, "s", ProvenanceKind::Design, "night window start (night clock)"),
            v("windowEnd", self.window().end_s, "s", ProvenanceKind::Design, "night window end (night clock)"),
            v("movementPx", c.movement_px as f64, "px", ProvenanceKind::MeasuredInSim, "9x the still keypoint jitter (p99)"),
            v("chord", c.chord_s, "s", ProvenanceKind::MeasuredInSim, "walked-distance chord, chosen on the episode's true path"),
            v("maxWalkSpeed", c.max_walk_speed_m_s as f64, "m/s", ProvenanceKind::Design, "faster chords are track jumps"),
            v("exitZone", c.exit_zone_m as f64, "m", ProvenanceKind::Design, "vanishing this close to the door = left the apartment"),
        ];
        if let Some(m) = &self.setup.model {
            p.push(v("sleepThreshold", m.threshold, "", ProvenanceKind::Design, "wake when P(wake) is at least this"));
        }
        p
    }

    /// One camera perception frame.
    pub fn perception(&mut self, clock_s: f64, frame: &PerceptionFrame) {
        self.builder.perception(clock_s, frame);
        if frame.people.iter().any(|p| p.role == Role::Staff) {
            self.carer_seen_s = Some(clock_s);
        }
        self.updated_s = clock_s;
        let a = self.live_activity();
        if a != self.activity {
            self.activity = a;
            self.since_s = clock_s;
        }
    }

    /// One breathing estimate of the ceiling radar, with its report-gate
    /// flag; only reportable estimates reach the card and the epochs' median.
    pub fn breathing(&mut self, clock_s: f64, rate_bpm: f32, flag: BreathingFlag) {
        self.builder.breathing(clock_s, rate_bpm, flag);
        if flag == BreathingFlag::Ok && rate_bpm.is_finite() {
            self.breathing = Some((clock_s, rate_bpm));
        }
    }


    /// Asleep now: in bed and the newest scorable epoch scored asleep.
    fn live_activity(&self) -> ResidentActivity {
        let Some(place) = self.builder.last_place() else {
            return ResidentActivity::NoData;
        };
        match place {
            EpochPlace::InBed => {
                let Some(m) = &self.setup.model else {
                    return ResidentActivity::InBed;
                };
                let closed = self.builder.closed();
                // Causal: the newest closed epoch with its look-ahead available.
                let asleep = closed.len().checked_sub(m.after + 1).is_some_and(|i| m.asleep(closed, i));
                if asleep {
                    ResidentActivity::Asleep
                } else {
                    ResidentActivity::AwakeInBed
                }
            }
            EpochPlace::OnBedEdge => ResidentActivity::OnBedEdge,
            EpochPlace::UpInRoom => ResidentActivity::UpInRoom,
            EpochPlace::OnFloor => ResidentActivity::OnFloor,
            EpochPlace::InBathroom => ResidentActivity::InBathroom,
            EpochPlace::OutOfRoom => ResidentActivity::OutOfRoom,
            EpochPlace::Unseen => ResidentActivity::NotObserved,
            EpochPlace::NoData => ResidentActivity::NoData,
        }
    }

    /// The live status card.
    pub fn status(&self) -> ResidentStatusCard {
        let fresh = self.breathing.filter(|(t, _)| self.updated_s - t <= BREATHING_FRESH_S);
        ResidentStatusCard {
            resident_id: self.setup.meta.resident_id.clone(),
            apartment_id: self.setup.meta.apartment_id.clone(),
            night: self.setup.meta.night.clone(),
            activity: self.activity,
            since_clock_s: self.since_s as f32,
            carer_present: self.carer_seen_s.is_some_and(|t| self.updated_s - t <= CARER_HOLD_S),
            breathing_bpm: fresh.map(|b| b.1),
            breathing_clock_s: fresh.map(|b| b.0 as f32),
            updated_clock_s: self.updated_s as f32,
            provenance: self.provenance("status card (room node)"),
        }
    }

    /// Score the epochs and summarise the night.
    pub fn finish(self) -> NightReport {
        let provenance_epochs = self.provenance("night summary (room node)");
        let provenance_timeline = self.provenance("sleep timeline (room node)");
        let params = self.parameters();
        let setup = self.setup;
        let features = self.builder.finish();
        let asleep: Vec<Option<bool>> = match &setup.model {
            Some(m) => m.score(&features).into_iter().map(Some).collect(),
            None => vec![None; features.len()],
        };
        let epochs: Vec<ActivityEpoch> = features.iter().zip(&asleep).map(|(f, a)| to_epoch(f, *a)).collect();
        let summary = night::summarise(&setup.meta, &epochs, &setup.night, provenance_epochs, params);
        let timeline = night::timeline(&setup.meta, &epochs, provenance_timeline);
        NightReport { epochs, summary, timeline }
    }
}

pub fn to_epoch(f: &EpochFeatures, asleep: Option<bool>) -> ActivityEpoch {
    ActivityEpoch {
        start_s: f.start_s as f32,
        place: f.place,
        frames: f.frames,
        movement: f.movement,
        carer: f.carer,
        breathing_bpm: f.breathing_bpm,
        asleep,
        walked_m: f.walked_m,
        walking_s: f.walking_s,
        aid_walking_s: f.aid_walking_s,
        sit_to_stand: f.sit_to_stand,
        radar_motion: f.radar_motion,
    }
}


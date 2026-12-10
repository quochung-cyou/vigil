//! The room node's sleep and behaviour insights (vigil-insights) inside the
//! ceiling node: it sees every perception result and breathing estimate the
//! node produces, so nothing extra crosses the bus while the night runs.
//! Configure it once per night; ask for the live status card at any time;
//! finish it for the night's epochs, summary and timeline (what leaves the
//! device).

use serde::{Deserialize, Serialize};
use vigil_contract::{
    InputDigest, PerceptionFrame, ResidentStatusCard, Zone,
};
use vigil_insights::clock::NightWindow;
use vigil_insights::epoch::EpochConfig;
use vigil_insights::night::{NightConfig, NightMeta};
use vigil_core::state::BreathingFlag;
use vigil_insights::{NodeInsights, NodeSetup, SleepModel};

/// One night's set-up for the room node's insights.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InsightsSetupMsg {
    pub resident_id: String,
    pub apartment_id: String,
    /// Date of the night's evening ("YYYY-MM-DD").
    pub night: String,
    /// Analysis window, night clock (seconds after the evening's midnight).
    pub window_start_s: f64,
    pub window_end_s: f64,
    /// Night clock at run time t = 0 of the camera and radar requests.
    pub clock0_s: f64,
    /// The apartment's confirmed zones (site map).
    pub zones: Vec<Zone>,
    /// The frozen sleep model, if one has been fitted.
    pub model: Option<SleepModel>,
    /// Not used: the insights no longer read care events (alarm episodes
    /// and staff responses are the room node's own `AlarmEpisode` records,
    /// vigil_care::episode). Kept only so the World's set-up still builds;
    /// removed together with `CeilingReq::InsightsEvent` (see msg.rs).
    pub node_source: String,
    pub staff_source: String,
    pub inputs: Vec<InputDigest>,
    pub notes: Vec<String>,
}

pub use vigil_insights::SleepModel as InsightsSleepModel;

/// Night clock of a wall-clock time (seconds after midnight) in a night
/// run: before noon belongs to the night of the previous evening.
pub fn night_clock(wall_clock_s: f64) -> f64 {
    if wall_clock_s < 12.0 * 3600.0 {
        wall_clock_s + vigil_insights::clock::DAY_S
    } else {
        wall_clock_s
    }
}

impl InsightsSetupMsg {
    /// The standard night: the default window (18:00 to 12:00 the next
    /// day), run time 0 at `start_clock_s` (wall clock, seconds after
    /// midnight).
    pub fn standard(
        resident_id: &str,
        apartment_id: &str,
        night: &str,
        start_clock_s: f64,
        zones: Vec<Zone>,
        model: Option<SleepModel>,
        node_source: &str,
        inputs: Vec<InputDigest>,
    ) -> Self {
        let w = NightWindow::default();
        InsightsSetupMsg {
            resident_id: resident_id.into(),
            apartment_id: apartment_id.into(),
            night: night.into(),
            window_start_s: w.start_s,
            window_end_s: w.end_s,
            clock0_s: night_clock(start_clock_s),
            zones,
            model,
            node_source: node_source.into(),
            staff_source: STAFF_APP_SOURCE.into(),
            inputs,
            notes: Vec::new(),
        }
    }
}

/// Event source of the staff app.
pub const STAFF_APP_SOURCE: &str = "staff-app";

/// What the room node sends for a finished night: the contract's
/// `RoomNodeInsights`, the shape the home's logs record (one definition).
pub use vigil_contract::RoomNodeInsights as InsightsReportMsg;

#[derive(Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct InsightsNode {
    state: Option<(NodeInsights, f64)>,
}

impl InsightsNode {
    pub fn configure(&mut self, s: InsightsSetupMsg) -> Result<(), String> {
        if s.window_end_s <= s.window_start_s {
            return Err(format!("insights window {}..{} is empty", s.window_start_s, s.window_end_s));
        }
        let setup = NodeSetup {
            meta: NightMeta {
                resident_id: s.resident_id,
                apartment_id: s.apartment_id,
                night: s.night,
                window: NightWindow { start_s: s.window_start_s, end_s: s.window_end_s },
            },
            epoch: EpochConfig::default(),
            night: NightConfig::default(),
            model: s.model,
            zones: s.zones,
            inputs: s.inputs,
            notes: s.notes,
        };
        self.state = Some((NodeInsights::new(setup)?, s.clock0_s));
        Ok(())
    }

    pub fn configured(&self) -> bool {
        self.state.is_some()
    }

    /// A perception result at run time `t`.
    pub fn perception(&mut self, t: f32, frame: &PerceptionFrame) {
        if let Some((ins, c0)) = self.state.as_mut() {
            ins.perception(*c0 + t as f64, frame);
        }
    }

    /// A breathing estimate at run time `t_s`, with its report-gate flag.
    pub fn breathing(&mut self, t_s: f64, rate_bpm: f32, flag: BreathingFlag) {
        if let Some((ins, c0)) = self.state.as_mut() {
            ins.breathing(*c0 + t_s, rate_bpm, flag);
        }
    }

    pub fn status(&self) -> Option<ResidentStatusCard> {
        self.state.as_ref().map(|(ins, _)| ins.status())
    }

    /// The finished night; the node is unconfigured afterwards.
    pub fn finish(&mut self) -> Result<InsightsReportMsg, String> {
        let (ins, _) = self.state.take().ok_or("insights not configured")?;
        let r = ins.finish();
        Ok(InsightsReportMsg { epochs: r.epochs, summary: r.summary, timeline: r.timeline })
    }
}

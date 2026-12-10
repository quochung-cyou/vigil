//! The in-process nodes' state, for the simulator's checkpoint (vigil-wing,
//! through vigil-world; feature `sim-checkpoint`, never in a shipped build:
//! gate check DEP-02 feature-firewall).
//!
//! A resumed run builds and provisions its `LocalBus` as the run did
//! ("construct, then restore"), then imports what the nodes became. No wire
//! message carries this: only the simulator, holding the bus in its own
//! process, reaches it (`ProductBus::local_nodes`). A node restored here
//! continues the same boot. It is not a power cycle, so the care node's
//! `BootStore` is carried as it is and never advanced.
//!
//! What is carried, node by node:
//! - ceiling: the radar pipeline and the insights builder whole, and the
//!   perceiver's running state (`vigil_perception::PerceiverState`; its
//!   network, calibration and room are what it was configured with);
//! - care: the rules, the episodes and the boot store, whole;
//! - robot: the mission, the head radar, the localiser and the odometry, whole.
//!
//! The encoding is postcard: exact for every f32 and f64, including the
//! infinities a few timers hold.

use crate::bus::LocalBus;
use crate::care::CareNode;
use crate::insights_node::InsightsNode;
use crate::radar_dsp::RadarDsp;
use crate::robot::RobotNode;
use serde::{Deserialize, Serialize};
use vigil_perception::PerceiverState;

/// One shape for export (by reference) and import (owned), so the two can
/// never list the fields in different orders.
#[derive(Serialize, Deserialize)]
struct BusState<C, A, R> {
    ceiling: C,
    care: A,
    robot: R,
}

#[derive(Serialize, Deserialize)]
struct CeilingState<R, P, I> {
    radar: R,
    perception: P,
    insights: I,
}

type Owned = BusState<CeilingState<RadarDsp, Option<PerceiverState>, InsightsNode>, CareNode, RobotNode>;

impl LocalBus {
    /// The care rules' running timers (the checkpoint test's snapshot points).
    pub fn care_timers(&self) -> vigil_care::engine::OpenTimers {
        self.care.engine.open_timers()
    }

    /// The nodes' state, as postcard bytes. A value postcard cannot carry
    /// (a field left out of its serde form) is refused by its path
    /// (vigil-contract `checkpoint_json::check`).
    pub fn export_state(&self) -> Result<Vec<u8>, String> {
        let LocalBus { ceiling, care, robot } = self;
        let crate::ceiling::CeilingNode { radar, perception, insights } = ceiling;
        let state = BusState {
            ceiling: CeilingState { radar, perception: perception.perceiver.as_ref().map(|p| p.export_state()), insights },
            care,
            robot,
        };
        vigil_contract::checkpoint_json::check(&state).map_err(|e| format!("product nodes: {e}"))?;
        postcard::to_allocvec(&state).map_err(|e| format!("product nodes: encode: {e}"))
    }

    /// Continue from `bytes` (`export_state` of a bus built and provisioned
    /// as this one was). The perceiver must be configured in both or in neither.
    pub fn import_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let s: Owned = postcard::from_bytes(bytes).map_err(|e| format!("product nodes: decode: {e}"))?;
        let BusState { ceiling: CeilingState { radar, perception, insights }, care, robot } = s;
        match (self.ceiling.perception.perceiver.as_mut(), perception) {
            (Some(p), Some(state)) => p.import_state(state),
            (None, None) => {}
            (have, want) => {
                return Err(format!(
                    "product nodes: the ceiling node's perceiver is {} here and {} in the checkpoint",
                    if have.is_some() { "configured" } else { "not configured" },
                    if want.is_some() { "configured" } else { "not configured" },
                ))
            }
        }
        self.ceiling.radar = radar;
        self.ceiling.insights = insights;
        self.care = care;
        self.robot = robot;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::ProductBus;
    use crate::msg::{CareReq, CeilingReq, ObservationMsg};
    use vigil_core::radar::ceiling_radar_config;
    use vigil_core::state::PersonState;
    use vigil_core::time::MonoS;

    fn obs(t: f32, state: PersonState) -> CareReq {
        CareReq::Observe(ObservationMsg {
            t: MonoS::from_f32(t),
            clock_s: 2.0 * 3600.0 + t,
            state,
            aid_distance_m: Some(0.4),
            aid_distance_bound_m: None,
            resident_pos: None,
        })
    }

    /// Export, import into a bus built the same way, export again: the same
    /// bytes; and from then on both buses answer every request alike. The
    /// care node, provisioned with a care plan, is restored with a fall alarm
    /// open and its debounce mid-way, and keeps its boot (a restore is not a
    /// power cycle).
    #[test]
    fn a_restored_bus_exports_its_bytes_and_answers_as_the_original() {
        let build = || {
            let mut b = LocalBus::default();
            b.care(CareReq::Provision(crate::msg::fixtures::care_plan(120.0))).unwrap();
            b.ceiling(CeilingReq::Configure(ceiling_radar_config())).unwrap();
            b
        };
        let mut a = build();
        for k in 0..40 {
            let t = k as f32 * 0.1;
            a.care(obs(t, if t < 1.0 { PersonState::LyingInBed } else { PersonState::LyingOnFloor })).unwrap();
        }
        a.care(obs(4.05, PersonState::Standing)).unwrap();
        let bytes = a.export_state().unwrap();
        let mut b = build();
        assert_ne!(b.export_state().unwrap(), bytes, "the original moved on from power-on");
        b.import_state(&bytes).unwrap();
        assert_eq!(b.export_state().unwrap(), bytes);
        assert_eq!(a.care.boot(), b.care.boot(), "the same boot, not a new one");
        for k in 0..100 {
            let t = 4.1 + k as f32 * 0.1;
            let s = if k < 30 { PersonState::Standing } else { PersonState::LyingOnFloor };
            assert_eq!(a.care(obs(t, s)).unwrap().rep, b.care(obs(t, s)).unwrap().rep, "t = {t}");
        }
        assert_eq!(a.export_state().unwrap(), b.export_state().unwrap());
    }

    #[test]
    fn a_checkpoint_that_does_not_decode_is_refused() {
        let mut b = LocalBus::default();
        let e = b.import_state(&[1, 2, 3]).unwrap_err();
        assert!(e.starts_with("product nodes: decode"), "{e}");
    }
}

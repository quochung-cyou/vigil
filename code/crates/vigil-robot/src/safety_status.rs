//! What the robot's safety controller (the TMS570, vigil-safety) reports in
//! its status frame that the mission acts on. The robot node passes it on
//! from the frame (vigil-nodes `RobotReq::Safety`); on hardware the frame
//! comes over UART1, in the simulator from the simulated controller. The
//! mission never reads world state.
//!
//! The controller stops the robot on its own (bumper, cliff, e-stop, neck
//! clutch, overspeed, heartbeat): it brakes and removes torque whatever the
//! main computer asks. The mission's part is to know it, ask for nothing
//! while it lasts, and say so (`mission`). Nothing here reads the walking-aid
//! hitch: no hitch kit is fitted to residents' walkers since walker delivery
//! was descoped (2026-11-15, docs/results/walker_delivery_descoped.md).

/// The latest status the safety controller sent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SafetyStatus {
    /// The controller is stopping the robot or holds it with torque off
    /// (its states Stopping and TorqueOff), for this reason (vigil-safety
    /// `StopReason::name`, e.g. "bumper contact"); None while it is ready
    /// or booting.
    pub stopped: Option<&'static str>,
}

/// The simulator's checkpoint (sim-checkpoint): the status is carried as its
/// text and `stopped` read back as a `&'static str`. Written by hand, not
/// derived: serde borrows an `Option<&str>` field from its input, which a
/// checkpoint read cannot lend for `'static`. Both directions name every
/// field (exhaustive destructuring). This crate cannot point into
/// vigil-safety's own names (it does not depend on it), so each distinct
/// name read is kept once for the process: restores leak at most one string
/// per name, and an equal name always reads back as the same `&'static str`.
#[cfg(feature = "sim-checkpoint")]
mod checkpoint {
    use super::SafetyStatus;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeSet;
    use std::sync::Mutex;

    #[derive(Serialize, Deserialize)]
    struct SafetyStatusText {
        stopped: Option<String>,
    }

    static NAMES: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

    fn kept(name: String) -> &'static str {
        let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
        match names.get(name.as_str()) {
            Some(&kept) => kept,
            None => {
                let kept: &'static str = Box::leak(name.into_boxed_str());
                names.insert(kept);
                kept
            }
        }
    }

    impl Serialize for SafetyStatus {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            let SafetyStatus { stopped } = *self;
            SafetyStatusText { stopped: stopped.map(str::to_owned) }.serialize(s)
        }
    }

    impl<'de> Deserialize<'de> for SafetyStatus {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            let SafetyStatusText { stopped } = SafetyStatusText::deserialize(d)?;
            Ok(SafetyStatus { stopped: stopped.map(kept) })
        }
    }
}

#[cfg(all(test, feature = "sim-checkpoint"))]
mod tests {
    use super::SafetyStatus;

    /// A stopped status goes through the checkpoint's bytes and comes back
    /// equal, and a name read twice is kept once.
    #[test]
    fn a_stopped_status_comes_back_from_the_checkpoint_bytes() {
        for status in [SafetyStatus { stopped: None }, SafetyStatus { stopped: Some("bumper contact") }] {
            let bytes = postcard::to_allocvec(&status).unwrap();
            let back: SafetyStatus = postcard::from_bytes(&bytes).unwrap();
            assert_eq!(back, status);
            assert_eq!(postcard::to_allocvec(&back).unwrap(), bytes);
        }
        let bytes = postcard::to_allocvec(&SafetyStatus { stopped: Some("e-stop pressed") }).unwrap();
        let (a, b): (SafetyStatus, SafetyStatus) = (postcard::from_bytes(&bytes).unwrap(), postcard::from_bytes(&bytes).unwrap());
        assert!(std::ptr::eq(a.stopped.unwrap(), b.stopped.unwrap()), "the name is kept once");
    }
}

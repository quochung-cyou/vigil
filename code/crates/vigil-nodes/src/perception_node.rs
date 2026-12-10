//! The room node's camera perception (vigil-perception, unchanged) as a node
//! service: the trained INT8 network through tract, tracking and posture.
//! Configure loads the model file on the node; each camera frame returns the
//! perception output and the walking-aid distance the care rules use.

use serde::{Deserialize, Serialize};
use std::path::Path;
use vigil_contract::{PerceptionFrame, PerceptionSpec};
use vigil_core::state::PersonState;
use vigil_perception::{Calibration, IrFrame, Perceiver, RoomContext};

/// vigil_perception::Calibration on the wire (equidistant fisheye).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CalibrationMsg {
    pub width: u32,
    pub height: u32,
    pub f_px: f64,
    pub cx: f64,
    pub cy: f64,
    pub position: [f64; 3],
    pub axis: [f64; 3],
    pub right: [f64; 3],
    pub down: [f64; 3],
}

impl From<Calibration> for CalibrationMsg {
    fn from(c: Calibration) -> Self {
        CalibrationMsg {
            width: c.width,
            height: c.height,
            f_px: c.f_px,
            cx: c.cx,
            cy: c.cy,
            position: c.position,
            axis: c.axis,
            right: c.right,
            down: c.down,
        }
    }
}

impl From<CalibrationMsg> for Calibration {
    fn from(c: CalibrationMsg) -> Self {
        Calibration {
            width: c.width,
            height: c.height,
            f_px: c.f_px,
            cx: c.cx,
            cy: c.cy,
            position: c.position,
            axis: c.axis,
            right: c.right,
            down: c.down,
        }
    }
}

/// vigil_perception::RoomContext on the wire.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomContextMsg {
    pub bathroom_door: Vec<[f32; 2]>,
    pub standing_at_bed: [f32; 2],
    pub mattress_m: f32,
    pub initial_state: PersonState,
    /// The room's fixed furniture boxes: [x, y, size x, size y, height, yaw] each (site layout).
    #[serde(default)]
    pub occluders: Vec<[f32; 6]>,
    /// The centroid estimate's measured bound at the known aid places ([x, y, m]) and elsewhere.
    #[serde(default)]
    pub aid_place_bounds: Vec<[f32; 5]>,
    #[serde(default)]
    pub aid_elsewhere_bound_m: Option<f32>,
    /// The evidence a walker region needs to take a place's row
    /// (vigil_perception::PlaceGate): (min cells, person gap px); None: none.
    #[serde(default)]
    pub aid_place_gate: Option<(u32, f32)>,
}

impl From<RoomContext> for RoomContextMsg {
    fn from(r: RoomContext) -> Self {
        RoomContextMsg {
            bathroom_door: r.bathroom_door,
            standing_at_bed: r.standing_at_bed,
            mattress_m: r.mattress_m,
            initial_state: r.initial_state,
            occluders: r.occluders.iter().map(|o| [o.centre[0], o.centre[1], o.size[0], o.size[1], o.size[2], o.yaw]).collect(),
            aid_place_bounds: r.aid_place_bounds,
            aid_elsewhere_bound_m: r.aid_elsewhere_bound_m,
            aid_place_gate: r.aid_place_gate.map(|g| (g.min_cells as u32, g.person_gap_px)),
        }
    }
}

impl From<RoomContextMsg> for RoomContext {
    fn from(r: RoomContextMsg) -> Self {
        RoomContext {
            bathroom_door: r.bathroom_door,
            standing_at_bed: r.standing_at_bed,
            mattress_m: r.mattress_m,
            initial_state: r.initial_state,
            occluders: r
                .occluders
                .iter()
                .map(|o| vigil_perception::walker::Occluder { centre: [o[0], o[1]], size: [o[2], o[3], o[4]], yaw: o[5] })
                .collect(),
            aid_place_bounds: r.aid_place_bounds,
            aid_elsewhere_bound_m: r.aid_elsewhere_bound_m,
            aid_place_gate: r.aid_place_gate.map(|(min_cells, person_gap_px)| vigil_perception::PlaceGate { min_cells: min_cells as usize, person_gap_px }),
        }
    }
}

/// Where the room's own frame lies in the frame the node is set up in
/// (vigil_perception::RoomFrame): setup = origin + R(yaw) · room.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomFrameMsg {
    pub origin: [f64; 2],
    pub yaw_rad: f64,
}

/// Start perception: the model file as the node sees it, the camera's calibration, the room.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PerceptionSetup {
    pub model_path: String,
    pub calibration: CalibrationMsg,
    pub room: RoomContextMsg,
    /// The room's exits on the floor plan (vigil_perception::room_exits), for the identity rules.
    #[serde(default)]
    pub exits: Vec<[f32; 2]>,
    /// The room's own frame, the one its walker place bounds were measured
    /// in, in this setup's frame: the walker is located there (ledger N-55).
    /// No default: the sender states it, the identity included.
    pub room_frame: RoomFrameMsg,
}

/// One perception step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PerceptionOut {
    pub frame: PerceptionFrame,
    /// Walking aid to the bed's standing point, as perceived, m.
    pub aid_distance_m: Option<f32>,
    /// Its error bound, m (the walker estimate's position_error_m), if known.
    #[serde(default)]
    pub aid_distance_bound_m: Option<f32>,
    /// How long the node's perception of the frame took on its CPU, ms
    /// (`Perceiver::perceive_timed`): measured, so beside the frame, not in it.
    pub latency_ms: f32,
    /// The resident's head on the floor plan when the frame sees them lying
    /// on the floor (`Perceiver::resident_lying_head`): with their position
    /// (the hips), their body axis, which the host passes to the robot
    /// (`ViewMsg::resident_head_pos`). Beside the frame, so the perception
    /// file is unchanged. Always sent (postcard); absent in older JSON: None.
    #[serde(default)]
    pub resident_head_m: Option<[f32; 2]>,
}

#[derive(Default)]
pub struct PerceptionNode {
    pub(crate) perceiver: Option<Perceiver>,
}

impl PerceptionNode {
    pub fn configure(&mut self, setup: PerceptionSetup) -> Result<PerceptionSpec, String> {
        let RoomFrameMsg { origin, yaw_rad } = setup.room_frame;
        let room_frame = vigil_perception::RoomFrame::new(origin, yaw_rad)?;
        let mut p = Perceiver::load(Path::new(&setup.model_path), setup.calibration.into(), setup.room.into())?;
        p.set_exits(setup.exits);
        p.set_room_frame(room_frame);
        let spec = p.spec();
        self.perceiver = Some(p);
        Ok(spec)
    }

    pub fn perceive(&mut self, t: f32, pixels: &[u8]) -> Result<PerceptionOut, String> {
        let p = self.perceiver.as_mut().ok_or("perception not configured")?;
        let (frame, latency_ms) = p.perceive_timed(&IrFrame { t, pixels })?;
        let resident_head_m = p.resident_lying_head(&frame);
        Ok(PerceptionOut { frame, aid_distance_m: p.aid_distance_m(), aid_distance_bound_m: p.aid_distance_bound_m(), latency_ms, resident_head_m })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `room_frame` has no default (ledger N-55): a perception setup that
    /// does not state it does not decode, so a sender built before it cannot
    /// set a node up in a frame the node would take for the room's own.
    #[test]
    fn a_perception_setup_without_its_room_frame_does_not_decode() {
        let calibration = CalibrationMsg {
            width: 320,
            height: 180,
            f_px: 100.0,
            cx: 160.0,
            cy: 90.0,
            position: [4.4, 0.1, 2.4],
            axis: [0.0, 0.0, -1.0],
            right: [1.0, 0.0, 0.0],
            down: [0.0, -1.0, 0.0],
        };
        let room = RoomContextMsg {
            bathroom_door: Vec::new(),
            standing_at_bed: [1.2, 2.0],
            mattress_m: 0.55,
            initial_state: PersonState::LyingInBed,
            occluders: Vec::new(),
            aid_place_bounds: Vec::new(),
            aid_elsewhere_bound_m: None,
            aid_place_gate: Some((6, 0.0)),
        };
        let setup = PerceptionSetup {
            model_path: "m.onnx".into(),
            calibration,
            room,
            exits: Vec::new(),
            room_frame: RoomFrameMsg { origin: [19.4, 4.72], yaw_rad: std::f64::consts::PI },
        };
        let mut v = serde_json::to_value(&setup).unwrap();
        assert_eq!(serde_json::from_value::<PerceptionSetup>(v.clone()).unwrap(), setup, "with it, it decodes");
        v.as_object_mut().unwrap().remove("room_frame").expect("the field is sent");
        let e = serde_json::from_value::<PerceptionSetup>(v).unwrap_err();
        assert!(e.to_string().contains("room_frame"), "{e}");
    }
}

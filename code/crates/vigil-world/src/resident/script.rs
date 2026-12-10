//! The night's behaviour timings [D].
//!
//! A behaviour model, not physics: how long each posture change takes, the
//! frail-gait speed and the fall. The home's resident model (vigil-wing)
//! runs each resident's night plan with these timings; reactions depend on
//! the world (the walking aid arriving, staff arriving).

/// Timings and speeds of a resident's night [D].
#[derive(Clone, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Script {
    pub asleep_until_s: f32,
    pub sit_up_s: f32,
    pub to_edge_s: f32,
    /// Longest wait on the bed edge for the aid before standing up anyway.
    pub max_wait_for_aid_s: f32,
    pub stand_up_s: f32,
    pub walk_speed_m_s: f32,
    /// Seated on the toilet on the scripted night, s [D: compressed for the
    /// demonstration; the routine nights use about 6.8 min, derived from
    /// Nakano 2024, see vigil-day schedule/mod.rs TOILET_VISIT_S].
    pub bathroom_s: f32,
    /// Washing at the basin after the toilet (residents without a walker), s [D].
    pub basin_s: f32,
    /// Distance walked on the way back before the fall.
    pub fall_after_m: f32,
    pub fall_duration_s: f32,
    pub sit_on_floor_s: f32,
    pub stand_from_floor_s: f32,
    pub edge_again_s: f32,
}

impl Default for Script {
    fn default() -> Self {
        Script {
            asleep_until_s: 55.0,
            sit_up_s: 4.0,
            to_edge_s: 3.0,
            max_wait_for_aid_s: 60.0,
            stand_up_s: 2.5,
            walk_speed_m_s: 0.35,
            bathroom_s: 40.0,
            basin_s: 30.0,
            fall_after_m: 1.7,
            fall_duration_s: 1.0,
            sit_on_floor_s: 6.0,
            stand_from_floor_s: 3.0,
            edge_again_s: 4.0,
        }
    }
}

//! One-for-one comparison of two HIL runs, and of a resim against the recording.

use crate::radar::RadarRun;
use crate::resim::EventOut;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EventMatch {
    pub matched: usize,
    /// Events of A with no counterpart (same kind and source, within the tolerance) in B.
    pub only_a: Vec<EventOut>,
    pub only_b: Vec<EventOut>,
    /// Largest |t_a - t_b| among matched events, seconds.
    pub max_dt_s: f32,
    pub messages_differ: usize,
}

/// Match events by (source, kind) in order, within `tol_s`.
pub fn match_events(a: &[EventOut], b: &[EventOut], tol_s: f32) -> EventMatch {
    let mut used = vec![false; b.len()];
    let mut m = EventMatch::default();
    for ea in a {
        let hit = b.iter().enumerate().find(|(i, eb)| {
            !used[*i] && eb.kind == ea.kind && eb.source == ea.source && (eb.t - ea.t).abs() <= tol_s
        });
        match hit {
            Some((i, eb)) => {
                used[i] = true;
                m.matched += 1;
                m.max_dt_s = m.max_dt_s.max((eb.t - ea.t).abs());
                if eb.message != ea.message {
                    m.messages_differ += 1;
                }
            }
            None => m.only_a.push(ea.clone()),
        }
    }
    m.only_b = b.iter().zip(&used).filter(|(_, u)| !**u).map(|(e, _)| e.clone()).collect();
    m
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RadarMatch {
    pub cases: usize,
    pub estimates_a: usize,
    pub estimates_b: usize,
    /// Estimates at the same frame with bit-identical rate, quality and distance.
    pub identical: usize,
    pub max_abs_rate_diff_bpm: f32,
    pub max_abs_distance_diff_m: f32,
    /// Worst |estimate - truth| over both runs (breathing accuracy), bpm.
    pub worst_error_bpm_a: f64,
    pub worst_error_bpm_b: f64,
}

pub fn match_radar(a: &[RadarRun], b: &[RadarRun]) -> RadarMatch {
    let mut m = RadarMatch { cases: a.len().min(b.len()), ..RadarMatch::default() };
    for (ra, rb) in a.iter().zip(b) {
        m.estimates_a += ra.estimates.len();
        m.estimates_b += rb.estimates.len();
        for ea in &ra.estimates {
            m.worst_error_bpm_a = m.worst_error_bpm_a.max((ea.rate_bpm as f64 - ea.truth_bpm).abs());
            if let Some(eb) = rb.estimates.iter().find(|e| e.t == ea.t) {
                if eb.rate_bpm.to_bits() == ea.rate_bpm.to_bits()
                    && eb.quality.to_bits() == ea.quality.to_bits()
                    && eb.distance_m.to_bits() == ea.distance_m.to_bits()
                {
                    m.identical += 1;
                }
                m.max_abs_rate_diff_bpm = m.max_abs_rate_diff_bpm.max((eb.rate_bpm - ea.rate_bpm).abs());
                m.max_abs_distance_diff_m = m.max_abs_distance_diff_m.max((eb.distance_m - ea.distance_m).abs());
            }
        }
        for eb in &rb.estimates {
            m.worst_error_bpm_b = m.worst_error_bpm_b.max((eb.rate_bpm as f64 - eb.truth_bpm).abs());
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_core::care::{EventKind, Severity};

    fn ev(t: f32, kind: EventKind, source: &str) -> EventOut {
        EventOut { t, kind, severity: Severity::Info, source: source.into(), message: "m".into() }
    }

    #[test]
    fn events_match_by_kind_source_and_time() {
        let a = vec![ev(1.0, EventKind::Fall, "ceiling-node-1"), ev(2.0, EventKind::RobotArrived, "robot")];
        let b = vec![ev(1.05, EventKind::Fall, "ceiling-node-1"), ev(9.0, EventKind::RobotArrived, "robot")];
        let m = match_events(&a, &b, 0.1);
        assert_eq!(m.matched, 1);
        assert!((m.max_dt_s - 0.05).abs() < 1e-6);
        assert_eq!(m.only_a.len(), 1);
        assert_eq!(m.only_b.len(), 1);
        assert_eq!(match_events(&a, &a, 0.0).matched, 2);
    }
}

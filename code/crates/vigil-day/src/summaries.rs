//! Sleep and mobility summaries computed from a resident's timeline.
//!
//! Definitions:
//! - Night window: the resident's alarm night as their room node is
//!   provisioned (`crate::care::config`, the demo home's: 21:00-07:00). It
//!   wraps midnight, so it is this day's evening followed by this day's early
//!   morning: the simulated day stands for a repeating day.
//! - Time in bed: lying or sitting in bed. Time asleep: asleep while in bed.
//! - Wake-ups: awakenings after falling asleep that are followed by more sleep
//!   in the window (the final morning awakening is not one).
//! - Bed exits: the product's bed-exit transition, from in bed (lying,
//!   sitting, on the edge; `vigil_care::rules::in_bed`) to standing or walking.
//! - Mean breathing: mean of the ceiling radar's estimates taken while asleep in bed.
//! - Walking distance: walking time x the resident's walking speed [D].
//! - Sit-to-stand: transitions from any seated state to standing or walking.

use crate::timeline::{at, compress, Span, DAY_S};
use vigil_care::rules::in_bed;
use vigil_care::CareConfig;
use vigil_contract::{BreathingSample, MobilitySummary, SleepSummary};
use vigil_core::state::PersonState as S;

fn lying_or_sitting_in_bed(s: S) -> bool {
    matches!(s, S::LyingInBed | S::SittingInBed)
}

fn walking(s: S) -> bool {
    matches!(s, S::Walking | S::WalkingWithAid)
}

fn seated(s: S) -> bool {
    matches!(
        s,
        S::SittingInBed
            | S::SittingOnBedEdge
            | S::SittingInChair
            | S::SittingInWheelchair
            | S::SittingOnFloor
    )
}

/// Total duration of spans, seconds. Folds from +0.0: an empty float `sum()`
/// is -0.0, which would reach the JSON as "-0.0".
fn total_s<'a>(spans: impl Iterator<Item = &'a Span>) -> f64 {
    spans.map(Span::duration_s).fold(0.0, |a, b| a + b)
}

/// The parts of `spans` inside [a, b), clipped, with `shift_s` added.
fn clip(spans: &[Span], a: f64, b: f64, shift_s: f64) -> Vec<Span> {
    spans
        .iter()
        .filter(|s| s.end_s > a && s.start_s < b)
        .map(|s| Span {
            start_s: s.start_s.max(a) + shift_s,
            end_s: s.end_s.min(b) + shift_s,
            act: s.act,
        })
        .collect()
}

/// The night window as one chronological sequence (a wrapping window's
/// morning part is shifted by a day so times keep increasing).
fn night(spans: &[Span], start_s: f64, end_s: f64) -> Vec<Span> {
    if start_s <= end_s {
        return clip(spans, start_s, end_s, 0.0);
    }
    let day = DAY_S as f64;
    let mut v = clip(spans, start_s, day, 0.0);
    v.extend(clip(spans, 0.0, end_s, day));
    compress(v)
}

fn in_window(t: f64, start_s: f64, end_s: f64) -> bool {
    if start_s <= end_s {
        (start_s..end_s).contains(&t)
    } else {
        t >= start_s || t < end_s
    }
}

/// `cfg`: the resident's care rules' settings as their room node is provisioned
/// (crate::care::config), whose night window this is.
pub fn sleep(spans: &[Span], breathing: &[BreathingSample], source: &str, cfg: &CareConfig) -> SleepSummary {
    let (ws, we) = (cfg.night_start_s as f64, cfg.night_end_s as f64);
    let n = night(spans, ws, we);
    let sum = |f: &dyn Fn(&Span) -> bool| total_s(n.iter().filter(|s| f(s)));
    let asleep = |s: &Span| s.act.asleep && lying_or_sitting_in_bed(s.act.state);
    let time_in_bed = sum(&|s| lying_or_sitting_in_bed(s.act.state));
    let time_asleep = sum(&asleep);
    // Runs of sleep separated by waking; wake-ups are the gaps between runs.
    let mut runs = 0u32;
    let mut prev_asleep = false;
    for s in &n {
        let a = asleep(s);
        if a && !prev_asleep {
            runs += 1;
        }
        prev_asleep = a;
    }
    let bed_exits = n
        .windows(2)
        .filter(|w| {
            in_bed(w[0].act.state)
                && matches!(w[1].act.state, S::Standing | S::Walking | S::WalkingWithAid)
        })
        .count() as u32;
    let rates: Vec<f32> = breathing
        .iter()
        .filter(|b| b.source == source && in_window(b.t as f64, ws, we))
        .filter(|b| asleep(at(spans, b.t as f64)))
        .map(|b| b.rate_bpm)
        .collect();
    SleepSummary {
        window_start_s: ws as f32,
        window_end_s: we as f32,
        time_in_bed_s: time_in_bed as f32,
        time_asleep_s: time_asleep as f32,
        wake_ups: runs.saturating_sub(1),
        bed_exits,
        efficiency: if time_in_bed > 0.0 {
            (time_asleep / time_in_bed) as f32
        } else {
            0.0
        },
        mean_breathing_bpm: if rates.is_empty() {
            0.0
        } else {
            rates.iter().sum::<f32>() / rates.len() as f32
        },
        // This day stands for a repeating day: the page counts over the wrapped window.
        staff_visits: None,
        robot_helps: None,
        asleep_breathing_range_bpm: None,
    }
}

pub fn mobility(spans: &[Span], walk_speed_m_s: f32) -> MobilitySummary {
    let walking_s = total_s(spans.iter().filter(|s| walking(s.act.state)));
    let aid_s = total_s(spans.iter().filter(|s| s.act.state == S::WalkingWithAid));
    let sit_to_stand = spans
        .windows(2)
        .filter(|w| {
            seated(w[0].act.state) && (w[1].act.state == S::Standing || walking(w[1].act.state))
        })
        .count() as u32;
    let distance = walking_s as f32 * walk_speed_m_s;
    MobilitySummary {
        walking_s: walking_s as f32,
        walking_distance_m: distance,
        mean_walking_speed_m_s: if walking_s > 0.0 {
            distance / walking_s as f32
        } else {
            0.0
        },
        sit_to_stand_count: sit_to_stand,
        uses_aid_fraction: if walking_s > 0.0 {
            (aid_s / walking_s) as f32
        } else {
            0.0
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::{hm, Act, Builder, Room};

    const BED: Room = Room::Bedroom;

    /// 22:00 in bed awake 30 min, asleep to 24:00; 00:00-03:00 asleep, a
    /// 10 min toilet trip, asleep to 06:00, awake in bed to 08:00, then up.
    fn night_with_one_trip() -> Vec<Span> {
        let mut b = Builder::new();
        b.hold_until(Act::asleep(S::LyingInBed, BED), hm(3, 0));
        b.hold(Act::awake(S::SittingOnBedEdge, BED), 60);
        b.hold(Act::awake(S::Standing, BED), 5);
        b.hold(Act::awake(S::WalkingWithAid, BED), 20);
        b.hold(Act::awake(S::InBathroom, Room::Bathroom), 300);
        b.hold(Act::awake(S::WalkingWithAid, BED), 20);
        b.hold_until(Act::awake(S::LyingInBed, BED), hm(3, 10));
        b.hold_until(Act::asleep(S::LyingInBed, BED), hm(6, 0));
        b.hold_until(Act::awake(S::LyingInBed, BED), hm(8, 0));
        b.hold(Act::awake(S::Standing, BED), 5);
        b.hold_until(Act::awake(S::SittingInChair, Room::Living), hm(22, 0));
        b.hold(Act::awake(S::LyingInBed, BED), 1800);
        b.hold_until(Act::asleep(S::LyingInBed, BED), DAY_S);
        b.finish()
    }

    fn sample(t: u32, rate: f32) -> BreathingSample {
        BreathingSample {
            t: t as f32,
            resident_id: "resident-9".into(),
            source: "ceiling-node-9".into(),
            rate_bpm: rate,
            truth_bpm: rate,
            quality: 10.0,
            distance_m: 1.6,
            snr_db: 20.0,
        }
    }

    #[test]
    fn sleep_summary_over_the_wrapping_night() {
        let spans = night_with_one_trip();
        let breathing = [
            sample(hm(1, 0), 14.0),
            sample(hm(4, 0), 16.0),
            sample(hm(22, 10), 30.0), // awake in bed: not counted
            sample(hm(12, 0), 30.0),  // outside the night window
        ];
        let s = sleep(&spans, &breathing, "ceiling-node-9", &crate::care::config(&crate::residents::roster()[0]));
        // In bed: 22:00-24:00 (2 h) + 00:00-07:00 (7 h) minus the trip: bed
        // edge 60 s (not lying or sitting in bed), standing, walking, bathroom.
        let trip = 60.0 + 5.0 + 20.0 + 300.0 + 20.0;
        let in_bed = 2.0 * 3600.0 + 7.0 * 3600.0 - trip;
        assert!((s.time_in_bed_s - in_bed as f32).abs() < 1e-3, "{s:?}");
        // Asleep: 22:30-24:00, 00:00-03:00, 03:10-06:00.
        let asleep = 1.5 * 3600.0 + 3.0 * 3600.0 + 2.0 * 3600.0 + 50.0 * 60.0;
        assert!((s.time_asleep_s - asleep as f32).abs() < 1e-3);
        assert_eq!(
            s.wake_ups, 1,
            "the 03:00 trip; the evening run joins the night across midnight"
        );
        assert_eq!(s.bed_exits, 1);
        assert!((s.efficiency - (asleep / in_bed) as f32).abs() < 1e-6);
        assert!((s.mean_breathing_bpm - 15.0).abs() < 1e-6);
        assert_eq!((s.window_start_s, s.window_end_s), (75_600.0, 25_200.0));
    }

    #[test]
    fn mobility_summary() {
        let spans = night_with_one_trip();
        let m = mobility(&spans, 0.4);
        assert_eq!(m.walking_s, 40.0);
        assert!((m.walking_distance_m - 16.0).abs() < 1e-5);
        assert!((m.mean_walking_speed_m_s - 0.4).abs() < 1e-6);
        assert_eq!(m.uses_aid_fraction, 1.0);
        // Bed edge -> standing at 03:00 and lying in bed -> standing at 08:00.
        // Lying is not seated; only the 03:00 one counts.
        assert_eq!(m.sit_to_stand_count, 1);
        let none = mobility(&[], 0.4);
        assert_eq!((none.walking_s, none.uses_aid_fraction), (0.0, 0.0));
        // Without an aid the fraction is +0.0, not -0.0 (it is written to JSON).
        let mut b = Builder::new();
        b.hold(Act::awake(S::Walking, BED), 30);
        b.hold_until(Act::awake(S::Standing, BED), DAY_S);
        let unaided = mobility(&b.finish(), 0.5);
        assert!(unaided.uses_aid_fraction == 0.0 && unaided.uses_aid_fraction.is_sign_positive());
        assert!(none.walking_s.is_sign_positive());
    }
}

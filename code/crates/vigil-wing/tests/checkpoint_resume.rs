//! A run resumed from a checkpoint is the uninterrupted run, byte for byte.
//!
//! For each window, the run goes from t = 0 to its end without a stop, and
//! at each pre-registered snapshot point it is checkpointed in memory
//! (`WingSim::snapshot`), after checking that the states the point is there
//! for are live (vigil-world `Liveness`, on the uninterrupted run). Then, per
//! point, a run built again from the same configuration restores that
//! checkpoint (`WingSim::restore`), runs to the end, and is written as
//! `vigil_wing_record` writes it. Its files must be the uninterrupted run's,
//! every one whole, but for the perception timing files (the host's wall
//! clock) and their manifest entries (vigil-wing run_diff). Also: a restored run,
//! checkpointed at once, gives the bytes it was restored from.
//!
//! Pre-registered on 2026-11-15, before the first run, from the published
//! showcase night's log (an earlier stack; the predicates are the guard). A
//! point is moved only when its predicate fails on the uninterrupted run,
//! never because the comparison fails, and a move is reported with the old
//! step, the new one and the predicate that failed.
//!
//! - Full detail, 20 s (amended from 12 s: below). The snapshot-taking run
//!   is also compared with a run that takes none: checkpointing changes
//!   nothing.
//!   - step 30 (0.30 s): a care debounce candidate (each room node's first
//!     perceived state waits out the 0.5 s debounce; confirmed at 0.5 s);
//!   - step 1006 (10.06 s): a ceiling radar's trace segment open, the first
//!     step it is in any apartment (Amendment 2; it was step 600, 6.0 s).
//! - Log detail, 240 s (`#[ignore]`: about 21 min in release on the twin;
//!   C1 runs it with --ignored, by Amendment 4; no verify passes --ignored;
//!   Amendment 5 replaces its window and points by a rule, below):
//!   - step 17377 (173.77 s; Amendment 3, it was step 17250, 172.5 s): the
//!     robot on its way to apartment 1's fall (169.1 s there), Responding and
//!     moving; the care rules' fall latch; a ceiling radar's trace open;
//!   - step 20500 (205.0 s): the fall latch still (the resident on the floor
//!     until staff arrive, about 217 s); the robot's head radar trace open
//!     (its breathing check, about 217 s).
//!
//! Revised before the first run (CAREHOME, engineering review): a second Full
//! point (step 30), and every care-timer predicate names its timer (the fall
//! latch at 172.5 s and 205.0 s) instead of "an alarm episode open".
//!
//! Amended on 2026-11-16, before any equivalence comparison ran: the first
//! attempt (a twin) was stopped by the liveness guard at step 600 (CAREHOME,
//! engineering review).
//! - The 6.0 s point was wrong: a ceiling radar's trace segment cannot open
//!   before about 10.05 s (5 s to determine the distance, then 5 s to
//!   settle). The first attempt's test run cost 34 s.
//! - The Full window is 20 s. The 240 s Log window stays as pre-registered,
//!   and step 30 stays.
//! - The second Full point is the step this rule gives, written here before
//!   the diagnostic `liveness_over_the_full_window` was read (it only
//!   supplies the number): "The first step within the 20 s Full window at
//!   which debounce_candidate and ceiling_trace_open are both live at the
//!   same step, in any apartment."
//! - The tail after that step must be at least 8 s; a shorter one is
//!   reported and the step is not shifted. If no step within 20 s meets the
//!   rule, that is reported and the window is not widened again.
//! - The rule's step, and the apartments carrying each flag there, are
//!   recorded below from the diagnostic's output.
//!
//! Amendment 2, on 2026-11-16, before any equivalence comparison ran
//! (CAREHOME, engineering review). The first amendment's rule cannot be met, by
//! construction. That rule was the engineering review's to confirm; it is replaced,
//! not met. The diagnostic, run with this header at sha256 37ad0575 (log
//! out-a1-logs/twin-job.log, sha256 2cd93a18), found no step within 20 s with
//! both flags live. In every apartment, apt-1 to apt-8 alike, the debounce
//! candidates hold over steps 1–50 (the first perceived states, confirmed at
//! 0.5 s, none changing after) and the ceiling trace segments are open from
//! step 1006 (10.06 s) to the end.
//! - The Full window stays 20 s, with two points: step 30 for
//!   debounce_candidate, as first pre-registered, and step 1006, the first
//!   step at which ceiling_trace_open is live in any apartment (all eight
//!   carry it there), read mechanically from the diagnostic. Its tail is
//!   9.94 s, at least 8 s.
//! - The Full window exercises only those two flags. The Log window's
//!   predicates hold robot_mid_leg, fall_latch and head_trace_open live at
//!   its points (17250, 20500). bathroom_timer and door_dwell are in no
//!   predicate. Each is exercised only if the Log liveness diagnostic shows
//!   it live at 17250 or 20500 in some apartment, and that is recorded from
//!   its output. Otherwise it is named as not exercised; no point is shifted
//!   for it. The pendant is exercised only by the vigil-ecall and pendant
//!   World tests (below).
//! - Before the Log window's comparison runs, its liveness at 17250 and
//!   20500 is checked with the same diagnostic (`liveness_over_the_log_window`).
//!   A pre-registered flag not live at its point stops it, reported; no point
//!   is shifted.
//! - Nothing else changes: the same comparisons, the same equality criteria.
//!
//! Amendment 3, on 2026-11-16, written before any Log comparison ran
//! (engineering review, CAREHOME). Evidence: the Log liveness diagnostic
//! `liveness_over_the_log_window`, run with this header at sha256 6f47a85f
//! (out-a1-logs/twin-job.log, the section from line 1415; log sha256
//! afc8671a).
//! - Old step 17250, new step 17377 (173.77 s).
//! - The predicate that failed at 17250: robot_mid_leg, live in no
//!   apartment there. Its runs, all in apt-1, are [(16952, 17212),
//!   (17377, 18057)]: the robot is not both Responding and moving over steps
//!   17213–17376 (172.13–173.76 s). At 17250, fall_latch (apt-1, from step
//!   16611) and ceiling_trace_open (apt-2, 3, 5–8) were live.
//! - The rule: "the first step at or after the pre-registered step at which
//!   the point's whole pre-registered predicate holds on the uninterrupted
//!   run". This is the header's original move rule (above), which Amendment 2
//!   had suspended for this case, and the same mechanical reading as
//!   Amendment 2's second Full point.
//! - At 17377 the predicate holds, all read from the printed runs:
//!   robot_mid_leg in apt-1, fall_latch in apt-1, ceiling_trace_open in six
//!   apartments (apt-2, 3, 5–8). Its tail is 66.23 s, at least 8 s.
//!   robot_mid_leg stays in the predicate.
//! - Coverage as measured: bathroom_timer, in no predicate, is live at both
//!   Log points (apt-4, steps 12091–23999), so it is exercised. door_dwell is
//!   live at no point of either window, in no apartment, so neither window
//!   exercises it: its restore is held by vigil-care's
//!   `a_restored_door_rule_runs_its_dwell_on_its_own_clock`. The pendant is
//!   covered by the vigil-ecall and pendant World tests (below).
//! - Nothing else changes: point 20500 (which holds: fall_latch and
//!   head_trace_open, both apt-1), every comparison and every equality
//!   criterion stay as they are.
//! - These windows run on a twin (an earlier HEAD with this work ported)
//!   until the landing tree can build the home. The twin proves equivalence
//!   only for the state that exists on its HEAD.
//!
//! Amendment 4, on 2026-11-16: the C1 procedure, registered by the
//! engineering review before any landing-tree data exists, and written here before
//! this work is cut. At C1, on the landing tree:
//! - (a) the Log liveness diagnostic (`liveness_over_the_log_window`) runs
//!   first;
//! - (b) a point whose whole predicate fails moves by Amendment 3's rule: the
//!   first step at or after it at which the whole predicate holds, with a
//!   tail of at least 8 s;
//! - (c) the C1 record gives the old and the new step, the flag that failed
//!   and the diagnostic's log sha256;
//! - (d) if no step qualifies, C1 stops and reports; there is no other shift
//!   and no widening;
//! - (e) the Full window's points stay as they are, and a Full assertion
//!   failure stops C1;
//! - the robot-pause ledger candidate (on the twin, apt-1's robot stops, or
//!   leaves Responding, for 1.6 s mid fall response: steps 17213–17376) is
//!   checked in that same diagnostic run.
//!
//! Amendment 5, the A1 amendment, on 2026-11-20 (engineering review, 2026-11-19;
//! CAREHOME), written before any run on the landing stack: the Log window
//! and its points by rule, not by value.
//! - Why: B40 (4221bc5d) descoped the walker errand. Resident 1's walker now
//!   stays out of her reach: she waits for it, then walks without it, and
//!   her fall comes at about 288 s or later (CAREHOME's B45 scripted-night
//!   spec), past the 240 s window; the robot starts its fall leg from its
//!   dock. The Log points 17377 and 20500 rest on the twin's apt-1 fall
//!   latch (step 16611), so they no longer describe the stack's night. No
//!   home builds on the landing tree before phase C re-measures the place
//!   bounds (PB22, #139), so no run can set new points before C.
//! - The latch step L: the first step at which apt-1's fall latch is true in
//!   the first Log-detail run on the stack after the place-bounds
//!   re-measure. That run is the latch search of `liveness_over_the_log_window`
//!   (tests/common `latch_step`: the showcase night at log detail, its whole
//!   scripted length, read step by step from step 0), which C1 runs first by
//!   Amendment 4 (a). Its log's sha256 is recorded in the C1 record when it
//!   runs. The run is deterministic, so every later run of the rule gives the
//!   same L; the comparison test runs the rule again.
//! - The points: L plus the offsets the Log points had from the latch they
//!   were set on, L + 766 (17377 − 16611; 7.66 s) and L + 3889 (20500 −
//!   16611; 38.89 s). Their predicates are unchanged.
//! - The window: the showcase night at log detail from t = 0 to the later
//!   point plus the tail the original rule gave it. Both numbers were
//!   pre-registered on 2026-11-15, before the first run (above): the Log
//!   window, 240 s, and its later point, step 20500 at 205.0 s, so the tail
//!   is 240.0 − 205.0 = 35.0 s, not a new number and nothing chosen after a
//!   run. The window is (L + 3889) · dt + 35.0 s.
//! - If apt-1's fall latch is never true before the showcase night's end,
//!   C1 stops and reports (Amendment 4 (d)).
//! - Amendment 4 applies to these points as written; the Full window and
//!   its points are unchanged (Amendment 4 (e)). Nothing is chosen after a
//!   run is seen: L, the points and the window all follow from this rule.
//!
//! Not covered here: a pendant exchange in flight. No home night fits a
//! pendant (only vigil-world's World-level tests do), so no window has one;
//! the pendant's clocks are held by vigil-ecall's
//! `a_restored_pendant_keeps_its_supervision_and_retry_clocks`, and a World
//! restored mid-press by vigil-world tests/pendant.rs
//! `a_world_restored_mid_press_goes_on_as_the_original`. Timers longer than
//! a window's tail (the long-bathroom stay, the mission's legs) are held past
//! their expiry by the product crates' own restored-timer tests.

mod common;

use common::{latch_step, log_point_steps, log_window, scratch, write};
use vigil_wing::run_diff::{self, Run};
use vigil_wing::sim::PROGRESS_EVERY_S;
use vigil_wing::{WingConfig, WingSim};
use vigil_world::world::{Detail, Liveness};

/// The Full detail window, s (amended from 12 s: see the header).
const FULL_S: f32 = 20.0;

/// A pre-registered snapshot point: its physics step and what must be live there.
struct Point {
    step: usize,
    what: &'static str,
    live: fn(&[Liveness]) -> bool,
}

fn any(l: &[Liveness], f: fn(&Liveness) -> bool) -> bool {
    l.iter().any(f)
}

/// The uninterrupted run: checkpointed at every point (its liveness checked
/// first), then run to the end and written into `dir`.
fn uninterrupted(cfg: &WingConfig, points: &[Point], dir: &std::path::Path) -> (Run, Vec<Vec<u8>>) {
    let mut sim = WingSim::new(cfg.clone());
    let mut snapshots = Vec::new();
    for p in points {
        sim.advance_to(p.step, PROGRESS_EVERY_S, &mut |_| {});
        let live = sim.liveness().unwrap();
        assert!((p.live)(&live), "step {}: not live: {} (pre-registered; report before moving it)\n{live:#?}", p.step, p.what);
        snapshots.push(sim.snapshot().unwrap());
    }
    let steps = sim.steps();
    sim.advance_to(steps, PROGRESS_EVERY_S, &mut |_| {});
    (write(sim.finish_run(std::time::Duration::ZERO), dir), snapshots)
}

/// A run built from `cfg`, restored from `snapshot`, run to the end and written into `dir`.
fn resumed(cfg: &WingConfig, snapshot: &[u8], dir: &std::path::Path) -> Run {
    let mut sim = WingSim::new(cfg.clone());
    sim.restore(snapshot).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sim.snapshot().unwrap(), snapshot, "restored, then checkpointed: other bytes");
    let steps = sim.steps();
    sim.advance_to(steps, PROGRESS_EVERY_S, &mut |_| {});
    write(sim.finish_run(std::time::Duration::ZERO), dir)
}

fn check_window(name: &str, cfg: WingConfig, points: &[Point], plain_too: bool) {
    let base = scratch(&format!("checkpoint-resume-{name}"));
    let (reference, snapshots) = uninterrupted(&cfg, points, &base.join("uninterrupted"));
    if plain_too {
        let plain = write(WingSim::new(cfg.clone()).run(), &base.join("plain"));
        let d = run_diff::compare(&plain, &reference, None).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(d.identical, "{name}: checkpointing changed the run:\n  {}", d.lines().join("\n  "));
    }
    for (p, snap) in points.iter().zip(&snapshots) {
        let r = resumed(&cfg, snap, &base.join(format!("resumed-{}", p.step)));
        let d = run_diff::compare(&reference, &r, None).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(d.identical, "{name}: resumed from step {} ({}) differs:\n  {}", p.step, p.what, d.lines().join("\n  "));
        eprintln!("{name}: resumed from step {} ({} bytes of checkpoint): every data file equal", p.step, snap.len());
    }
}

/// The Full window's points (the header: step 30 as first pre-registered,
/// step 1006 by Amendment 2).
fn full_points() -> [Point; 2] {
    [
        Point { step: 30, what: "a care debounce candidate", live: |l| any(l, |x| x.debounce_candidate) },
        Point { step: 1006, what: "a ceiling radar's trace segment open", live: |l| any(l, |x| x.ceiling_trace_open) },
    ]
}

/// The Log window's points from the latch step `latch` (Amendment 5: L + 766
/// and L + 3889), with the predicates pre-registered for 17377 and 20500.
fn log_points(latch: usize) -> [Point; 2] {
    let [first, second] = log_point_steps(latch);
    [
        Point {
            step: first,
            what: "the robot Responding and moving; the care rules' fall latch; a ceiling radar's trace open",
            live: |l| any(l, |x| x.robot_mid_leg) && any(l, |x| x.fall_latch) && any(l, |x| x.ceiling_trace_open),
        },
        Point {
            step: second,
            what: "the care rules' fall latch; the robot's head radar trace open",
            live: |l| any(l, |x| x.fall_latch) && any(l, |x| x.head_trace_open),
        },
    ]
}

fn full_window() -> WingConfig {
    WingConfig { duration_s: FULL_S, ..WingConfig::default() }
}

/// The Log window and its points by Amendment 5's rule, from a run of the
/// latch search (tests/common `latch_step`); the latch step, the points and
/// the window are printed for the C1 record.
fn log_window_by_rule() -> (WingConfig, [Point; 2]) {
    let latch = latch_step().expect("apt-1's fall latch is never true on the showcase night at log detail: C1 stops (Amendment 4 (d))");
    let (cfg, points) = (log_window(latch), log_points(latch));
    assert_eq!(cfg.detail, Detail::Log);
    eprintln!(
        "A1 amendment: apt-1's fall latch first true at step {latch} ({:.2} s); Log points {} and {}; window {:.2} s",
        latch as f32 * cfg.dt,
        points[0].step,
        points[1].step,
        cfg.duration_s
    );
    (cfg, points)
}

#[test]
fn a_run_resumed_at_full_detail_writes_the_uninterrupted_runs_bytes() {
    let cfg = full_window();
    assert_eq!(cfg.detail, Detail::Full);
    check_window("full-20s", cfg, &full_points(), true);
}

#[test]
#[ignore = "the latch search, then the home at log detail to the rule's window end, resumed twice; C1 runs it with --ignored (Amendments 4 and 5)"]
fn a_run_resumed_mid_fall_response_writes_the_uninterrupted_runs_bytes() {
    let (cfg, points) = log_window_by_rule();
    check_window("log-by-rule", cfg, &points, false);
}

/// Every liveness flag, by name.
const FLAGS: [(&str, fn(&Liveness) -> bool); 8] = [
    ("robot_mid_leg", |x| x.robot_mid_leg),
    ("debounce_candidate", |x| x.debounce_candidate),
    ("bathroom_timer", |x| x.bathroom_timer),
    ("fall_latch", |x| x.fall_latch),
    ("door_dwell", |x| x.door_dwell),
    ("ceiling_trace_open", |x| x.ceiling_trace_open),
    ("head_trace_open", |x| x.head_trace_open),
    ("pendant_in_flight", |x| x.pendant_in_flight),
];

/// Where each liveness flag holds over the uninterrupted window `cfg`, step
/// by step and apartment by apartment, and at each of its points which
/// apartments carry each flag and whether the point's predicate holds: the
/// evidence its points are set on. It prints, per flag and apartment, the
/// steps it holds as (first, last) runs, then one report per point.
fn liveness_over(cfg: WingConfig, points: &[Point]) {
    let (dt, window_s) = (cfg.dt, cfg.duration_s);
    let mut sim = WingSim::new(cfg);
    let steps = sim.steps();
    let ids: Vec<String> = sim.apts.iter().map(|a| a.id.clone()).collect();
    // runs[flag][apartment]: the steps it holds, as (first, last) runs.
    let mut runs: Vec<Vec<Vec<(usize, usize)>>> = vec![vec![Vec::new(); ids.len()]; FLAGS.len()];
    let mut at_points = Vec::new();
    for step in 0..steps {
        sim.advance_to(step, PROGRESS_EVERY_S, &mut |_| {});
        let live = sim.liveness().unwrap();
        for (k, (_, f)) in FLAGS.iter().enumerate() {
            for (a, l) in live.iter().enumerate() {
                if f(l) {
                    match runs[k][a].last_mut() {
                        Some(r) if r.1 + 1 == step => r.1 = step,
                        _ => runs[k][a].push((step, step)),
                    }
                }
            }
        }
        at_points.extend(points.iter().filter(|p| p.step == step).map(|p| (p, live.clone())));
    }
    for ((name, _), per_apt) in FLAGS.iter().zip(&runs) {
        for (id, r) in ids.iter().zip(per_apt) {
            eprintln!("liveness {name} {id}: steps {r:?}");
        }
    }
    for p in points.iter().filter(|p| p.step >= steps) {
        eprintln!("point step {}: past the {window_s} s window's {steps} steps", p.step);
    }
    for (p, live) in at_points {
        let holds = if (p.live)(&live) { "holds" } else { "DOES NOT HOLD" };
        eprintln!("point step {} ({:.2} s, tail {:.2} s of the {window_s} s window): {}: predicate {holds}", p.step, p.step as f32 * dt, (steps - p.step) as f32 * dt, p.what);
        for (name, f) in FLAGS {
            let carrying: Vec<&String> = live.iter().zip(&ids).filter(|(l, _)| f(l)).map(|(_, id)| id).collect();
            eprintln!("  {name}: {carrying:?}");
        }
    }
}

/// The diagnostic over the Full window (its second point was read from it:
/// the header's Amendment 2).
#[test]
#[ignore = "a diagnostic over the 20 s Full window: run with --ignored --nocapture"]
fn liveness_over_the_full_window() {
    liveness_over(full_window(), &full_points());
}

/// The same diagnostic over the Log window, run before its comparison: each
/// point's flags must be live there (the header). Its latch search is the
/// run that defines the latch step (Amendment 5).
#[test]
#[ignore = "the latch search, then a diagnostic over the rule's Log window: run with --ignored --nocapture"]
fn liveness_over_the_log_window() {
    let (cfg, points) = log_window_by_rule();
    liveness_over(cfg, &points);
}

/// A snapshot of a WingSim mid-run (every apartment's World, its product
/// nodes and its records inside it) decodes, and a run restored from it
/// encodes to the same bytes: encode, decode, encode. This is the round trip
/// the equivalence windows rely on, on its own; a contract type that leaves a
/// field out (a supine resident's `lying_side`) once broke it. At two steps
/// of one run: 1.5 s (the first perceived states in the debounce) and 11 s
/// (the ceiling radars' trace segments open, the records longer).
#[test]
fn a_snapshot_mid_run_decodes_and_encodes_to_the_same_bytes() {
    let cfg = WingConfig { duration_s: 12.0, ..WingConfig::default() };
    let mut source = WingSim::new(cfg.clone());
    for step in [150, 1100] {
        source.advance_to(step, PROGRESS_EVERY_S, &mut |_| {});
        let bytes = source.snapshot().unwrap();
        let mut restored = WingSim::new(cfg.clone());
        restored.restore(&bytes).unwrap_or_else(|e| panic!("step {step}: {e}"));
        assert_eq!(restored.tick(), step);
        assert_eq!(restored.snapshot().unwrap(), bytes, "step {step}: restored, then checkpointed: other bytes");
        eprintln!("round trip at step {step}: {} bytes of checkpoint, encode-decode-encode equal", bytes.len());
    }
}

/// A checkpoint refused on its bytes restores nothing: the run is still at
/// step 0 and checkpoints to the bytes it had before.
#[test]
fn a_damaged_checkpoint_is_refused_by_name_and_restores_nothing() {
    let cfg = WingConfig { duration_s: 1.0, ..WingConfig::default() };
    let mut source = WingSim::new(cfg.clone());
    source.advance_to(50, PROGRESS_EVERY_S, &mut |_| {});
    let good = source.snapshot().unwrap();
    let mut damaged = Vec::new();
    let mut flipped = good.clone();
    let k = flipped.len() / 2;
    flipped[k] ^= 0x40;
    damaged.push(("a flipped byte", flipped, "sha256"));
    let mut foreign = good.clone();
    foreign[3] ^= 1;
    damaged.push(("another magic", foreign, "not a vigil-wing checkpoint"));
    let mut future = good.clone();
    future[16..20].copy_from_slice(&(vigil_wing::checkpoint::FORMAT_VERSION + 1).to_le_bytes());
    damaged.push(("a later format version", future, "format version"));
    damaged.push(("cut short", good[..good.len() - 100].to_vec(), "body bytes"));
    damaged.push(("cut to its header", good[..30].to_vec(), "truncated"));
    for (what, bytes, says) in damaged {
        let mut sim = WingSim::new(cfg.clone());
        let before = sim.snapshot().unwrap();
        let e = sim.restore(&bytes).expect_err(what);
        assert!(e.to_string().contains(says), "{what}: {e}");
        assert_eq!(sim.tick(), 0, "{what}: restored a step");
        assert_eq!(sim.snapshot().unwrap(), before, "{what}: restored something");
    }
    // The good one restores, at its step.
    let mut sim = WingSim::new(cfg);
    sim.restore(&good).unwrap();
    assert_eq!(sim.tick(), 50);
}

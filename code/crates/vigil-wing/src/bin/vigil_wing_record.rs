//! Simulate nights in the care home and write everything shown or analysed
//! of them, each from one run of the whole home.
//!
//!   vigil_wing_record --out-dir DIR [--site-dir ../web/public/recordings]
//!       the showcase night (02:00, scripted): the wing's overview, every
//!       apartment's own recording (the Twin) with its camera perception,
//!       and the night's logs
//!   vigil_wing_record --routine N [--first-night K] [--day-seed S] --out-dir DIR
//!       N routine nights, 19:00 to 07:00 (the residents' seeded routines),
//!       as logs for the analytics (`<run>_log.json`) and the wing's summaries
//!   vigil_wing_record --routine-window HH:MM SECONDS [--day D] --out-dir DIR
//!       one routine window from HH:MM on day D for SECONDS (days join at
//!       midnight), e.g. DAY's 19:00 on day 0 to 24:00 on day 1
//!   [--detail full|log]                       full: every apartment's frames and
//!       perception; log: the logs only (default for routine runs)
//!   vigil_wing_record --layout-only --out FILE
//!       the wing's layout alone (`output::WingLayoutRecord`: the overview's
//!       `layout` and `apartments`, each apartment with its care places),
//!       simulating nothing, as plain JSON; the
//!       committed fixtures/wing/layout.json is this (vigil-wing
//!       tests/layout_fixture.rs holds it equal). No --date needed.
//!   vigil_wing_record --check                 run and check the story, write nothing;
//!       without --date, the showcase night on its evening (below)
//!   vigil_wing_record --plan-only             print each apartment's plan for the
//!       run (a routine run: where each resident is at the start and every
//!       planned arrival, with its clock time), simulate nothing
//!   [--model FILE] [--sleep-model FILE] [--duration S] [--seed N] [--force]
//!       --sleep-model: ANALYTICS' frozen sleep model (`vigil_insights fit`)
//!       for the room nodes' insights; without it they run, sleep unscored
//!   [--commissioning]
//!       the nights that measure the walker place bounds again after an aid
//!       place moved (vigil_world::place_bounds; docs/ROBOT_SENSORS.md,
//!       walker place bounds): the room nodes run on the table's rows at the
//!       layout's aid places and the table's elsewhere bound at the others
//!       (a table from another model is still refused). The run's manifest
//!       lists every uncalibrated aid place per apartment; the check fails
//!       such a run ("commissioning run: …; not publishable"), which writes
//!       its run folder all the same (other failures still need --force) and
//!       is never published: no --site-dir
//!   [--commit SHA | --draft]
//!       the run's stamp, for a run that writes its run folder (below)
//!
//! A run that writes its run folder (--out-dir) is stamped with the commit
//! its code is at, never asked of git (ledger N-29): `--commit SHA` or
//! `VIGIL_COMMIT`, a full commit id, exported once by the person starting
//! the data step, from a clean checkout of its own:
//!
//!     export VIGIL_COMMIT=$(tools/provenance/stamp.sh from-checkout "$ROOT")
//!
//! stamp.sh refuses an archive copy, a subdirectory, and a checkout with
//! uncommitted or untracked changes; the export then leaves VIGIL_COMMIT
//! empty, which the run refuses, as it refuses "+wip", "-dirty", short and
//! differing ids (vigil-provenance `stamp`). `--draft`, a run that publishes
//! nothing (no --site-dir), records `"draft": true` and no commit. Every
//! manifest entry records the stamp, the command as run (vigil-provenance
//! `recorded_command`) and the inputs by content: the files the World reads
//! (`vigil_world::inputs`, each one by name) and the sleep model. All of it
//! is taken before anything is simulated: a refusal exits 2 and writes
//! nothing. --check, --plan-only and --layout-only write no run folder and
//! take no stamp: a --commit or --draft given to one is ignored, and stderr
//! says so ("ignored: this run writes no run folder"). --commit with --draft
//! contradict each other and are refused on every run.
//!
//! Every run needs `--date YYYY-MM-DD`, the evening it starts on (the
//! showcase: 2026-11-11, its 02:00 is the next morning; a routine series:
//! night K's evening, night K + i is i days later; DAY's window: the D−1
//! evening). It dates the run in every meta (`calendar`, with the site's
//! timezone), so every reader shows the same local date and time. The one
//! exception is `--check` of the showcase night (no --out-dir, --plan-only,
//! --routine or --routine-window: the nightly gate's wing-story step):
//! without --date it runs on the showcase's evening (`site::SHOWCASE_EVENING`),
//! read as --date reads it.
//!
//! DIR gets the plain JSON (what the tools read: the camera stream renderer,
//! the QNX HIL, the day, the analytics); --site-dir gets the gzip copies the
//! website serves (`recordings/<file>.json.gz`, see vigil_wing::output).
//! Every room node runs its ceiling camera and the perception model
//! (default: the INT8 model from perception/export.py); there is no run
//! without it. Each run prints its wall time per simulated hour.
//!
//! Exits non-zero if a story check fails (a night did not happen as its plans
//! say); files are then written only with --force. Missed detections are
//! scores, not failures: they are printed and recorded in the summaries.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;
use vigil_contract::{RunCalendar, WingRecording};
use vigil_wing::{output, site, story, HomeRun, WingConfig, WingSim};
use vigil_world::Detail;

const USAGE: &str = "usage: vigil_wing_record --date YYYY-MM-DD (--out-dir DIR [--site-dir DIR] [--commit SHA | --draft] | --check | --plan-only) \
[--routine N [--first-night K] | --routine-window HH:MM SECONDS [--day D]] [--day-seed S] [--detail full|log] \
[--model FILE] [--sleep-model FILE] [--duration S] [--seed N] [--force] [--commissioning]\n       \
--out-dir: stamped by --commit SHA or VIGIL_COMMIT (export VIGIL_COMMIT=$(tools/provenance/stamp.sh from-checkout \"$ROOT\") \
in a clean checkout), or --draft, a run that publishes nothing\n       \
vigil_wing_record --check [--detail full|log] [--model FILE] [--sleep-model FILE] [--duration S] [--seed N] [--commissioning]: \
the showcase night, without --date on the showcase's evening\n       vigil_wing_record --layout-only --out FILE";

/// What a run that writes no run folder says on stderr of a `--commit` or `--draft` given to it.
const STAMP_IGNORED: &str = "ignored: this run writes no run folder";

/// `--commit` with `--draft` contradict each other on every run, writing or not: refused with
/// vigil-provenance's own text for the pair, the rule set every generator shares.
fn stamp_flags_agree(commit: Option<&str>, draft: bool) -> Result<(), String> {
    if draft && commit.is_some() {
        vigil_provenance::stamp_from(commit, None, true)?;
    }
    Ok(())
}

/// A run that writes no run folder takes no stamp: a `--commit` or `--draft` given to it is
/// ignored, not dropped silently.
fn say_stamp_ignored(commit: Option<&str>, draft: bool) {
    if commit.is_some() || draft {
        eprintln!("{STAMP_IGNORED}");
    }
}

/// `--layout-only --out FILE`: the wing's layout record, nothing simulated; with the
/// `--commit SHA` and `--draft` it was given, which it ignores (it writes no run folder).
fn layout_only(rest: &[String]) -> Result<(PathBuf, Option<String>, bool), String> {
    let refused = || format!("--layout-only takes --out FILE (and ignores --commit SHA or --draft) and nothing else\n{USAGE}");
    let (mut out, mut commit, mut draft) = (None, None, false);
    let mut it = rest.iter();
    while let Some(k) = it.next() {
        match k.as_str() {
            "--out" if out.is_none() => out = Some(PathBuf::from(it.next().ok_or_else(refused)?)),
            "--commit" if commit.is_none() => commit = Some(it.next().ok_or_else(refused)?.clone()),
            "--draft" if !draft => draft = true,
            _ => return Err(refused()),
        }
    }
    stamp_flags_agree(commit.as_deref(), draft)?;
    Ok((out.ok_or_else(refused)?, commit, draft))
}

struct Args {
    out_dir: Option<PathBuf>,
    site_dir: Option<PathBuf>,
    check: bool,
    /// `--plan-only`: print the run's plans, simulate nothing.
    plan_only: bool,
    force: bool,
    duration: Option<f32>,
    seed: Option<u64>,
    model: Option<PathBuf>,
    /// `--sleep-model FILE`: ANALYTICS' frozen sleep model for the room nodes' insights.
    sleep_model: Option<vigil_wing::sim::SleepModelFile>,
    sleep_model_path: Option<PathBuf>,
    routine: Option<u32>,
    first_night: u32,
    day_seed: u64,
    /// `--routine-window HH:MM SECONDS`: start clock on `--day`, length.
    window: Option<(f32, f32)>,
    day: i64,
    detail: Option<Detail>,
    /// `--date YYYY-MM-DD`: the evening the run (the first routine night) starts on
    /// (`--check` of the showcase night without it: the showcase's evening).
    calendar: Option<RunCalendar>,
    /// `--commissioning`: the nights that measure the place bounds again (WingConfig::commissioning).
    commissioning: bool,
    /// `--commit SHA`: the commit this run's code is at (else `VIGIL_COMMIT`).
    commit: Option<String>,
    /// `--draft`: a run that publishes nothing, recorded with no commit.
    draft: bool,
    /// The stamp of a run that writes its run folder (vigil-provenance `stamp`), taken by
    /// `args()` before anything is simulated; None: the run writes no run folder.
    stamp: Option<vigil_provenance::Stamp>,
}

/// "19:00" → seconds after midnight.
fn clock_arg(s: &str) -> Result<f32, String> {
    let (h, m) = s.split_once(':').ok_or(format!("{s}: give HH:MM"))?;
    let h: u32 = h.parse().map_err(|e| format!("{s}: {e}"))?;
    let m: u32 = m.parse().map_err(|e| format!("{s}: {e}"))?;
    if h > 23 || m > 59 {
        return Err(format!("{s}: not a time of day"));
    }
    Ok((h * 3600 + m * 60) as f32)
}

/// The command line's arguments, and the stamp of a run that writes its run folder: from
/// `--commit`, `--draft` and `VIGIL_COMMIT` (vigil-provenance `stamp`, the rule set every
/// generator shares), never from git. `--plan-only` writes nothing, even with `--out-dir`; a run
/// that writes no run folder says so of a `--commit` or `--draft` it was given.
fn args() -> Result<Args, String> {
    let mut a = args_from(std::env::args().skip(1))?;
    if a.out_dir.is_some() && !a.plan_only {
        a.stamp = Some(vigil_provenance::stamp(a.commit.as_deref(), a.draft)?);
    } else {
        say_stamp_ignored(a.commit.as_deref(), a.draft);
    }
    Ok(a)
}

/// The arguments `argv` (the program name dropped), as `args()` reads the command line's.
fn args_from(argv: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut a = Args {
        out_dir: None,
        site_dir: None,
        check: false,
        plan_only: false,
        force: false,
        duration: None,
        seed: None,
        model: None,
        sleep_model: None,
        sleep_model_path: None,
        routine: None,
        first_night: 0,
        day_seed: vigil_day::DEFAULT_SEED,
        window: None,
        day: 0,
        detail: None,
        calendar: None,
        commissioning: false,
        commit: None,
        draft: false,
        stamp: None,
    };
    let mut it = argv.into_iter();
    while let Some(k) = it.next() {
        let mut val = || it.next().ok_or(format!("{k} needs a value"));
        match k.as_str() {
            "--date" => a.calendar = Some(site::calendar(&val()?)?),
            "--out-dir" => a.out_dir = Some(val()?.into()),
            "--site-dir" => a.site_dir = Some(val()?.into()),
            "--check" => a.check = true,
            "--force" => a.force = true,
            "--duration" => a.duration = Some(val()?.parse().map_err(|e| format!("--duration: {e}"))?),
            "--seed" => a.seed = Some(val()?.parse().map_err(|e| format!("--seed: {e}"))?),
            "--model" => a.model = Some(val()?.into()),
            "--sleep-model" => {
                let p: PathBuf = val()?.into();
                a.sleep_model = Some(vigil_wing::sim::SleepModelFile::load(&p)?);
                a.sleep_model_path = Some(p);
            }
            "--routine" => a.routine = Some(val()?.parse().map_err(|e| format!("--routine: {e}"))?),
            "--first-night" => a.first_night = val()?.parse().map_err(|e| format!("--first-night: {e}"))?,
            "--day-seed" => a.day_seed = val()?.parse().map_err(|e| format!("--day-seed: {e}"))?,
            "--routine-window" => {
                let start = clock_arg(&val()?)?;
                let length: f32 = val()?.parse().map_err(|e| format!("--routine-window length: {e}"))?;
                a.window = Some((start, length));
            }
            "--day" => a.day = val()?.parse().map_err(|e| format!("--day: {e}"))?,
            "--detail" => {
                a.detail = Some(match val()?.as_str() {
                    "full" => Detail::Full,
                    "log" => Detail::Log,
                    o => return Err(format!("--detail {o}: use full or log")),
                })
            }
            "--plan-only" => a.plan_only = true,
            "--commissioning" => a.commissioning = true,
            "--commit" => a.commit = Some(val()?),
            "--draft" => a.draft = true,
            "-h" | "--help" => return Err(USAGE.into()),
            o => return Err(format!("unknown argument {o}\n{USAGE}")),
        }
    }
    stamp_flags_agree(a.commit.as_deref(), a.draft)?;
    if a.out_dir.is_none() && !a.check && !a.plan_only {
        return Err(format!("give --out-dir DIR, --check or --plan-only\n{USAGE}"));
    }
    // `--check` of the showcase night alone (the nightly gate's wing-story step) runs on the
    // showcase's evening, read as `--date` reads it (site::calendar). A run that writes
    // (--out-dir), plans (--plan-only) or runs routine nights still needs its --date.
    let showcase_check = a.check && a.out_dir.is_none() && !a.plan_only && a.routine.is_none() && a.window.is_none();
    if a.calendar.is_none() && showcase_check {
        a.calendar = Some(site::calendar(site::SHOWCASE_EVENING)?);
    }
    if a.calendar.is_none() {
        return Err(format!("give --date YYYY-MM-DD, the evening the run starts on (the showcase: {})\n{USAGE}", site::SHOWCASE_EVENING));
    }
    if a.site_dir.is_some() && a.out_dir.is_none() {
        return Err(format!("--site-dir needs --out-dir (the plain JSON the tools read)\n{USAGE}"));
    }
    if a.commissioning && a.site_dir.is_some() {
        return Err(format!("--commissioning: a commissioning run is never published; drop --site-dir\n{USAGE}"));
    }
    if a.draft && a.site_dir.is_some() {
        return Err(format!("--draft: a draft run is never published; drop --site-dir\n{USAGE}"));
    }
    Ok(a)
}

/// `--plan-only`: each apartment's plan for `cfg`'s run, as the run plans it
/// (vigil-wing `routine::routine_window` for a routine run, `plan::tonight`
/// for the scripted night): the place at the start and every planned
/// arrival with its clock time, and the apartment World's seed.
fn print_plans(cfg: &WingConfig) {
    let clock = |s: f64| {
        let s = s.rem_euclid(86_400.0) as u32;
        format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    };
    match &cfg.nights {
        vigil_wing::sim::Nights::Scripted => {
            for (i, p) in vigil_wing::plan::tonight().iter().enumerate() {
                println!("apt-{} (seed {}): {}", i + 1, cfg.apartment_seed(i), p.summary());
            }
        }
        vigil_wing::sim::Nights::Routine { day_seed, first_day } => {
            let wing = vigil_wing::layout::build();
            let fp = vigil_day::places::FloorPlan::new(&wing.apartment);
            for (i, profile) in vigil_day::residents::roster().into_iter().enumerate() {
                let start = cfg.start_clock_s.round() as u32;
                let night = vigil_wing::routine::routine_window(&profile, &fp, *day_seed, *first_day, start, cfg.duration_s.round() as u32);
                let arrivals: Vec<String> = night.arrivals.iter().map(|(t, place)| format!("{} {place:?}", clock(start as f64 + t))).collect();
                println!(
                    "apt-{} (seed {}, {}walking aid): {}",
                    i + 1,
                    cfg.apartment_seed(i),
                    if profile.uses_walking_aid { "" } else { "no " },
                    arrivals.join(", ")
                );
            }
        }
    }
}

fn opt(v: Option<f32>, unit: &str) -> String {
    v.map(|x| format!("{x:.1}{unit}")).unwrap_or("-".into())
}

fn report(rec: &WingRecording) {
    println!(
        "{:<6} {:<62} {:>6} {:>6} {:>9} {:>8}  detection (reference -> room node, s)",
        "apt", "night", "alerts", "alarms", "response", "bpm err"
    );
    let (mut truths, mut found, mut undetectable) = (0, 0, 0);
    for s in &rec.summaries {
        let det: Vec<String> = s
            .detection
            .iter()
            .take(12)
            .map(|d| match (d.detected_t, &d.not_detectable) {
                // A long stay raised early inside the true stay is detected, and said to be early (N-61).
                (Some(t), _) => match d.early_by_s {
                    Some(lead) => format!("{:?} {:.1}->{:.1} (early by {lead:.1} s)", d.kind, d.true_t, t),
                    None => format!("{:?} {:.1}->{:.1}", d.kind, d.true_t, t),
                },
                (None, Some(_)) => format!("{:?} {:.1}->not detectable", d.kind, d.true_t),
                (None, None) => format!("{:?} {:.1}->MISSED", d.kind, d.true_t),
            })
            .collect();
        let more = s.detection.len().saturating_sub(12);
        truths += s.detection.len();
        found += s.detection.iter().filter(|d| d.detected_t.is_some()).count();
        undetectable += s.detection.iter().filter(|d| d.not_detectable.is_some()).count();
        println!(
            "{:<6} {:<62} {:>6} {:>6} {:>9} {:>8}  {}{} (false alerts {})",
            s.apartment_id,
            s.night,
            s.alerts,
            s.alarms,
            opt(s.staff_response_s, " s"),
            opt(s.breathing_mean_abs_error_bpm, ""),
            det.join(", "),
            if more > 0 { format!(" … {more} more") } else { String::new() },
            s.false_alerts
        );
    }
    let false_alerts: u32 = rec.summaries.iter().map(|s| s.false_alerts).sum();
    let early = rec.summaries.iter().flat_map(|s| &s.detection).filter(|d| d.early_by_s.is_some()).count();
    println!(
        "detection: {found}/{} detectable reference alerts raised by the room nodes, {early} of them early ({undetectable} not detectable with the installed devices), {false_alerts} false alerts",
        truths - undetectable
    );
    for v in &rec.visits {
        println!(
            "  call {:<6} {:<16} alerted {:>8.1}  ack {:>8}  arrived {:>8}  left {:>8}  {} ({:.0} m walk)",
            v.apartment_id,
            format!("{:?}", v.reason),
            v.alerted_t,
            opt(v.acknowledged_t, ""),
            opt(v.arrived_t, ""),
            opt(v.left_t, ""),
            v.staff_id,
            v.walk_m
        );
    }
}

/// Share of time the perceived resident state equals the true one, per apartment.
fn state_agreement(run: &HomeRun) {
    let at = |v: &[vigil_contract::StateChange], t: f32| v.iter().rev().find(|c| c.t <= t).map(|c| c.state);
    for a in &run.logs.apartments {
        let n = (run.logs.duration_s / 1.0) as usize;
        let agree = (0..n).filter(|&i| at(&a.perceived, i as f32) == at(&a.truth.states, i as f32)).count();
        let slept: f32 = a
            .truth
            .asleep
            .windows(2)
            .filter(|w| w[0].on)
            .map(|w| w[1].t - w[0].t)
            .sum::<f32>()
            + a.truth.asleep.last().filter(|f| f.on).map_or(0.0, |f| run.logs.duration_s - f.t);
        println!(
            "  {} {}: perceived state = true state {:.1} % of the time; {} true state changes, {} perceived; asleep {:.1} h",
            a.apartment_id,
            a.resident_id,
            100.0 * agree as f64 / n.max(1) as f64,
            a.truth.states.len(),
            a.perceived.len(),
            slept / 3600.0
        );
    }
}

/// One run of the home with `cfg`; a run that writes its run folder records `prov`, its
/// provenance taken before the run (`main`), in both manifests.
fn run_one(a: &Args, cfg: WingConfig, prov: Option<output::Provenance>) -> Result<bool, String> {
    let started = Instant::now();
    let sim = WingSim::new(cfg);
    let plans = sim.plans.clone();
    let run_id = sim.cfg.run_id();
    println!("== {run_id}: posture source: {}", sim.posture_source());
    let duration = sim.cfg.duration_s;
    let mut run = sim.run_with_progress(vigil_wing::sim::PROGRESS_EVERY_S * 10.0, |t| {
        let wall = started.elapsed().as_secs_f32();
        let eta = wall / t * (duration - t);
        println!("  t = {t:>6.0} s of {duration:.0} s ({wall:.0} s wall, about {eta:.0} s to go)");
    });
    let wall = started.elapsed().as_secs_f64();
    let rec = &run.wing;
    println!(
        "simulated {:.0} s of {} apartments in {wall:.1} s wall: {:.0} s wall per simulated hour of the whole home; {} events, {} breathing estimates, {} staff calls",
        rec.meta.duration_s,
        rec.apartments.len(),
        wall / (rec.meta.duration_s as f64 / 3600.0),
        rec.events.len(),
        // In the apartments' logs: the wing overview carries no breathing (vigil_wing::sim).
        run.breathing_estimates(),
        rec.visits.len()
    );
    for line in run.cost.lines() {
        println!("{line}");
    }
    report(rec);
    state_agreement(&run);
    let verdicts: Vec<_> = run.robot_depth.iter().flat_map(|(apt, v)| v.iter().map(move |s| (apt, s))).collect();
    for (apt, s) in &verdicts {
        println!("{}", s.line(apt));
    }
    let decisive = verdicts.iter().filter(|(_, s)| s.decisive()).count();
    println!(
        "robot depth verdicts: {} of {decisive} agree with the truth; {} not decisive (staff with the resident)",
        verdicts.iter().filter(|(_, s)| s.agrees()).count(),
        verdicts.len() - decisive
    );
    for m in story::not_detectable(&run.wing) {
        println!("  not detectable: {m}");
    }
    for m in story::misses(&run.wing).iter().take(40) {
        println!("  missed: {m}");
    }
    // Every robot errand, held to its legs' time bounds (vigil_wing::errands).
    for (apt, errands) in story::errands_of(&run.logs) {
        for e in errands {
            println!("robot errand: {apt} {}", e.line(vigil_wing::errands::leg_bound_s));
        }
    }
    // Nobody and nothing jumps (#79), on each apartment's 10 Hz frames; a
    // run that keeps no frames (--detail log) cannot be held to it.
    let roster = vigil_day::residents::roster();
    let motion: Vec<(String, Vec<vigil_wing::motion::MotionFault>)> = run
        .apartments
        .iter()
        .filter(|(rec, _)| !rec.frames.is_empty())
        .filter_map(|(rec, _)| {
            let apt = rec.meta.apartment.as_ref().map_or(rec.meta.id.as_str(), |a| a.id.as_str()).to_string();
            let number = vigil_wing::motion::apartment_number(rec)?;
            let walk = roster.iter().find(|p| p.number == number)?.walk_speed_m_s;
            let mut faults = vigil_wing::motion::pelvis_faults(rec, walk);
            faults.extend(vigil_wing::motion::walker_faults(rec, walk));
            faults.extend(vigil_wing::motion::parked_robot_faults(rec));
            faults.extend(vigil_wing::motion::door_faults(rec));
            faults.extend(vigil_wing::motion::footprint_faults(rec, &rec.layout));
            Some((apt, faults))
        })
        .collect();
    if motion.is_empty() {
        println!("motion rule: not checked, the run keeps no apartment frames (--detail log)");
    } else {
        let n: usize = motion.iter().map(|(_, f)| f.len()).sum();
        println!("motion rule: {n} fault(s) over {} apartments' 10 Hz frames", motion.len());
    }
    for u in &run.uncalibrated_aid_places {
        println!("uncalibrated aid place: {} {} at ({:.3}, {:.3}) m: {}", u.apartment_id, u.place, u.at[0], u.at[1], u.reason.text());
    }
    for (apt, k) in &run.kneels {
        println!("carer kneel: {apt} {}", k.line());
    }
    let all_failures = story::check(&run.wing, &run.logs, &plans, &motion, &run.uncalibrated_aid_places, &run.kneels);
    run.wing.meta.acceptance = Some(story::acceptance(&run.wing, &all_failures));
    let (failures, known) = story::split_known(&all_failures);
    for k in &known {
        println!("  known finding {} ({}; decided by {}): {} — {}", k.key, k.owner, k.decided, k.failure, k.cause);
    }
    if failures.is_empty() {
        println!(
            "check: the night happened as planned in every apartment, but for {} known finding(s) published with the run",
            known.len()
        );
    } else {
        println!("check: FAILED ({}):", failures.len());
        for f in &failures {
            println!("  {f}");
        }
    }
    // A commissioning run is recorded for its frames (the nights that measure
    // the place bounds again): its own failure does not hold back its run
    // folder, any other failure does. It is never published (no --site-dir;
    // output::write_run refuses a site folder for it).
    let holds_back = failures.iter().filter(|f| !(a.commissioning && f.key == story::COMMISSIONING)).count();
    if let Some(out) = &a.out_dir {
        if holds_back == 0 || a.force {
            let mut prov = prov.ok_or("a run that writes its run folder is stamped before it runs (args)")?;
            let written = output::write_run(&mut run, out, a.site_dir.as_deref())?;
            prov.uncalibrated_aid_places = run.uncalibrated_aid_places.clone();
            prov.render_backend = Some(run.cost.camera_backend.into());
            println!("provenance: {}", output::update_manifest(out, false, &written, &prov)?.display());
            if let Some(site) = &a.site_dir {
                println!("provenance: {}", output::update_manifest(site, true, &written, &prov)?.display());
            }
            for w in &written {
                println!(
                    "wrote {:<44} {:>7.2} MB json{}  sha256 {}",
                    w.file,
                    w.json_bytes as f64 / 1e6,
                    w.site_bytes.map(|b| format!(", {:>6.2} MB on the site", b as f64 / 1e6)).unwrap_or_default(),
                    &w.sha256[..16]
                );
            }
            let site: usize = written.iter().filter_map(|w| w.site_bytes).sum();
            if site > 0 {
                println!("site total: {:.1} MB", site as f64 / 1e6);
            }
        } else {
            println!("nothing written (the story check failed; --force writes anyway)");
        }
    }
    Ok(failures.is_empty())
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if let Some(i) = argv.iter().position(|a| a == "--layout-only") {
        let rest: Vec<String> = argv.iter().enumerate().filter(|(k, _)| *k != i).map(|(_, a)| a.clone()).collect();
        let out = match layout_only(&rest) {
            Ok((out, commit, draft)) => {
                say_stamp_ignored(commit.as_deref(), draft);
                out
            }
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        };
        let json = match output::layout_record_json(&vigil_wing::layout::build()) {
            Ok(j) => j,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
            if let Err(e) = std::fs::create_dir_all(dir) {
                eprintln!("{}: {e}", dir.display());
                return ExitCode::FAILURE;
            }
        }
        if let Err(e) = std::fs::write(&out, &json) {
            eprintln!("{}: {e}", out.display());
            return ExitCode::FAILURE;
        }
        println!("{}: the wing's layout record, {} bytes, sha256 {}", out.display(), json.len(), output::sha256_hex(&json));
        return ExitCode::SUCCESS;
    }
    let a = match args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let calendar = a.calendar.clone().expect("args() gives every run its calendar");
    let configs: Vec<WingConfig> = match (a.window, a.routine) {
        (Some((start, length)), _) => vec![WingConfig::routine_window(a.day_seed, a.day, start, length, calendar)],
        // Night K + i is the evening `--date` + i.
        (None, Some(n)) => match (0..n)
            .map(|i| Ok(WingConfig::routine(a.day_seed, a.first_night + i, calendar.plus_days(i as i64)?)))
            .collect::<Result<Vec<_>, String>>()
        {
            Ok(c) => c,
            Err(e) => {
                eprintln!("--date: {e}");
                return ExitCode::from(2);
            }
        },
        (None, None) => vec![WingConfig { calendar, ..WingConfig::default() }],
    };
    let mut ok = true;
    for mut cfg in configs {
        if let Some(d) = a.detail {
            cfg.detail = d;
        }
        if let Some(d) = a.duration {
            cfg.duration_s = d;
        }
        if let Some(s) = a.seed {
            cfg.seed = s;
        }
        if a.plan_only {
            print_plans(&cfg);
            continue;
        }
        cfg.sleep_model = a.sleep_model.clone();
        cfg.commissioning = a.commissioning;
        if let Some(m) = &a.model {
            cfg.perception_model = m.clone();
        }
        if !cfg.perception_model.exists() {
            eprintln!(
                "perception model not found at {}: train and export it (perception/README.md)",
                cfg.perception_model.display()
            );
            return ExitCode::from(2);
        }
        // A run that writes its run folder: its provenance before anything is simulated, its
        // stamp (args), command and inputs by content (the one list, read once here as the
        // loaders read each once). An input it cannot record is refused like the stamp.
        let prov = match &a.stamp {
            Some(stamp) => match output::run_inputs(&cfg, a.sleep_model_path.as_deref()).and_then(|f| output::Provenance::of_run(stamp.clone(), &f)) {
                Ok(p) => Some(p),
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::from(2);
                }
            },
            None => None,
        };
        match run_one(&a, cfg, prov) {
            Ok(pass) => ok &= pass,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(argv: &[&str]) -> Result<Args, String> {
        args_from(argv.iter().map(|s| s.to_string()))
    }

    /// `--check` alone (the nightly gate's wing-story step) checks the
    /// showcase night on the showcase's evening, as `--check --date <that
    /// evening>` does; `--check --date D` runs on D.
    #[test]
    fn a_check_without_a_date_runs_on_the_showcase_evening() {
        let showcase = site::calendar(site::SHOWCASE_EVENING).unwrap();
        assert_eq!(parse(&["--check"]).unwrap().calendar, Some(showcase.clone()));
        assert_eq!(parse(&["--check", "--date", site::SHOWCASE_EVENING]).unwrap().calendar, Some(showcase));
        let d = parse(&["--check", "--date", "2026-11-20"]).unwrap().calendar.unwrap();
        assert_eq!(d, site::calendar("2026-11-20").unwrap());
        assert_eq!(d.date, "2026-11-20");
    }

    /// A run that writes (`--out-dir`, with or without `--check`) still needs
    /// `--date`, refused with the same text as before; so do `--plan-only`
    /// and a check of routine nights, whose evening is not the showcase's.
    #[test]
    fn a_run_that_writes_plans_or_runs_routine_nights_still_needs_its_date() {
        let refused = format!("give --date YYYY-MM-DD, the evening the run starts on (the showcase: {})\n{USAGE}", site::SHOWCASE_EVENING);
        let cases: [&[&str]; 6] = [
            &["--out-dir", "X"],
            &["--check", "--out-dir", "X"],
            &["--plan-only"],
            &["--check", "--plan-only"],
            &["--check", "--routine", "2"],
            &["--check", "--routine-window", "19:00", "3600"],
        ];
        for argv in cases {
            assert_eq!(parse(argv).err().as_deref(), Some(refused.as_str()), "{argv:?}");
        }
    }

    /// `--draft` publishes nothing, so it is refused with `--site-dir`, as `--commissioning` is.
    /// The flags are read here; the stamp is `args()`'s, from them and the environment
    /// (tests/run_provenance.rs runs the binary).
    #[test]
    fn a_draft_is_never_published_and_the_stamps_flags_are_read() {
        let refused = format!("--draft: a draft run is never published; drop --site-dir\n{USAGE}");
        let site = parse(&["--date", "2026-11-11", "--out-dir", "X", "--site-dir", "S", "--draft"]);
        assert_eq!(site.err().as_deref(), Some(refused.as_str()));
        let draft = parse(&["--date", "2026-11-11", "--out-dir", "X", "--draft"]).unwrap();
        assert!(draft.draft && draft.commit.is_none() && draft.stamp.is_none());
        let sha = "0123456789abcdef0123456789abcdef01234567";
        let stamped = parse(&["--date", "2026-11-11", "--out-dir", "X", "--commit", sha]).unwrap();
        assert_eq!((stamped.commit.as_deref(), stamped.draft), (Some(sha), false));
    }

    /// `--commit` with `--draft` is refused on every run, writing or not, before any other
    /// refusal, with vigil-provenance's text for the pair; `--layout-only` reads the two flags
    /// under the same rule, and nothing else beside `--out FILE`.
    #[test]
    fn the_stamps_flags_together_are_refused_on_every_run() {
        let sha = "0123456789abcdef0123456789abcdef01234567";
        let pair = vigil_provenance::stamp_from(Some(sha), None, true).unwrap_err();
        let cases: [&[&str]; 4] = [
            &["--date", "2026-11-11", "--out-dir", "X", "--draft", "--commit", sha],
            &["--check", "--commit", sha, "--draft"],
            &["--plan-only", "--draft", "--commit", sha],
            &["--draft", "--commit", sha],
        ];
        for argv in cases {
            assert_eq!(parse(argv).err().as_deref(), Some(pair.as_str()), "{argv:?}");
        }
        let layout = |argv: &[&str]| layout_only(&argv.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(layout(&["--out", "F", "--draft", "--commit", sha]).err().as_deref(), Some(pair.as_str()));
        assert_eq!(layout(&["--draft", "--commit", sha]).err().as_deref(), Some(pair.as_str()));
        assert_eq!(layout(&["--out", "F", "--commit", sha]).unwrap(), (PathBuf::from("F"), Some(sha.to_string()), false));
        assert_eq!(layout(&["--draft", "--out", "F"]).unwrap(), (PathBuf::from("F"), None, true));
        assert_eq!(layout(&["--out", "F"]).unwrap(), (PathBuf::from("F"), None, false));
        let refused: [&[&str]; 4] = [&["--draft"], &["--out", "F", "--seed", "1"], &["--out", "F", "--out", "G"], &["--out"]];
        for argv in refused {
            assert!(layout(argv).unwrap_err().starts_with("--layout-only takes --out FILE"), "{argv:?}");
        }
    }
}

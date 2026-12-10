//! A validation run's records against an earlier run's, as Amendment 1 of
//! docs/results/breathing_gate_preregistration.md fixes the comparison of
//! the re-selection run with the regen-2 run (34f8b1c).
//!
//! Each record keeps its estimate's measures and the product's flag under the
//! gate frozen when the run was made (night.rs `flag`). Between the two runs
//! the frozen motion share went from 0.0 to 0.10 (e2a35653) and nothing that
//! computes a measure changed. So, line by line:
//! - with the `"flag":"…"` member blanked on both sides (a text
//!   substitution: no JSON is written again, no number printed again), the
//!   lines are byte-identical;
//! - (a) the earlier run's flag is gate_flag of its gate on the record's
//!   stored measures, and (b) this run's flag is gate_flag of this build's
//!   gate on them, wherever the stored measures decide it;
//! - (c) the flags differ exactly on the records whose motion share is above
//!   the earlier gate's and within this one's (0 < fastShare ≤ 0.10).
//!
//! Any other difference, of any size, is a stop.
//!
//! Where the stored measures do not decide the flag: the record keeps the
//! modulation SNR and the peak quality as f32 (BreathingEstimate), while the
//! product gated the f64 values they were rounded from. A stored value whose
//! f32 rounding interval contains its threshold may have come from either
//! side of it, so neither (a) nor (b) can be checked on that record: it is
//! checked by (c) alone, and counted. The motion share is stored as the f64
//! the product compared, and each number is read back with Rust's correctly
//! rounded parser, so it is exact.

use crate::gate::Gate;
use crate::provenance::sha256_hex;
use std::path::Path;
use vigil_core::state::BreathingFlag;
use vigil_radar::breathing::{gate_flag, BreathingConfig, GATE_MAX_FAST_SHARE, GATE_MIN_MOTION_SNR_DB, GATE_MIN_QUALITY};

/// The gate the regen-2 run's records were flagged under: vigil-radar's
/// GATE_* at 34f8b1c (breathing.rs:208-210 there), before e2a35653 set the
/// motion share to 0.10.
pub const REGEN2_GATE: Gate = Gate { min_motion_snr_db: 15.0, min_quality: 2.0, max_fast_share: 0.0 };

/// The record files a validation run writes.
pub const RECORD_FILES: [&str; 2] = ["records_val.jsonl", "records_test.jsonl"];

/// The regen-2 run's record files, by their sha256 (the pre-registration's section 2).
pub const REGEN2_RECORDS_SHA256: [(&str, &str); 2] = [
    ("records_val.jsonl", "c01324c2ef87802e78d1947aebc5345ce32cc313c81d1a1fa876c7052767fbd7"),
    ("records_test.jsonl", "6da350517d27ce63f0284943fe2965fa6f8945f5028dd69edbf8c16680a02901"),
];

const FLAG_KEY: &str = "\"flag\":\"";

/// The two runs' gates. They may differ only in the motion share, the later one
/// the larger: then exactly the records in between change their flag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rule {
    pub old: Gate,
    pub new: Gate,
}

impl Rule {
    /// The regen-2 run against a run of this build (its frozen GATE_*).
    pub fn regen2_against_this_build() -> Result<Rule, String> {
        Rule::new(REGEN2_GATE, Gate { min_motion_snr_db: GATE_MIN_MOTION_SNR_DB, min_quality: GATE_MIN_QUALITY, max_fast_share: GATE_MAX_FAST_SHARE })
    }

    pub fn new(old: Gate, new: Gate) -> Result<Rule, String> {
        if old.min_motion_snr_db != new.min_motion_snr_db || old.min_quality != new.min_quality || !(old.max_fast_share < new.max_fast_share) {
            return Err(format!("the gates must differ only in a larger motion share: {old:?} against {new:?}"));
        }
        Ok(Rule { old, new })
    }

    /// The motion share lies above the earlier gate's and within this one's.
    pub fn in_band(&self, fast_share: f64) -> bool {
        fast_share > self.old.max_fast_share && fast_share <= self.new.max_fast_share
    }
}

/// The gate `g` with no amplitude-contrast test: the records compared were
/// flagged before the breath-pause freeze, and they carry no contrast.
fn config(g: Gate) -> BreathingConfig {
    BreathingConfig { min_motion_snr_db: g.min_motion_snr_db, min_quality: g.min_quality, max_fast_share: g.max_fast_share, min_amplitude_contrast: None, ..BreathingConfig::default() }
}

/// The values a stored measure may have had before it was rounded to f32, as
/// far as a comparison with `threshold` goes: itself, or the two sides of the
/// threshold when its rounding interval contains it.
fn sides(stored: f64, threshold: f64) -> Vec<f64> {
    let v = stored as f32;
    if stored.is_nan() || v as f64 != stored {
        // Not a rounded f32 (or not a number, which stays one): as it is.
        return vec![stored];
    }
    if v.is_infinite() {
        // An f32 infinity may be a finite f64 beyond f32's range.
        return vec![stored, stored.signum() * f64::MAX];
    }
    // Every f64 that rounds to v lies within these (the halfway points, both counted).
    let (lo, hi) = ((v.next_down() as f64 + stored) / 2.0, (stored + v.next_up() as f64) / 2.0);
    if lo <= threshold && threshold <= hi {
        vec![threshold.next_down(), threshold]
    } else {
        vec![stored]
    }
}

/// gate_flag on a record's stored measures, or None when they do not decide it
/// (the module comment). The records hold no amplitude contrast: with
/// `cfg`'s contrast test on, every flag the earlier checks pass is Pause.
pub fn flag_decided(cfg: &BreathingConfig, fast_share: f64, motion_snr_db: f64, quality: f64) -> Option<BreathingFlag> {
    let qs = sides(quality, cfg.min_quality);
    let mut flags = sides(motion_snr_db, cfg.min_motion_snr_db).into_iter().flat_map(|s| qs.iter().map(move |&q| gate_flag(cfg, fast_share, s, f64::NAN, q)));
    let first = flags.next()?;
    flags.all(|f| f == first).then_some(first)
}

/// What one pair of files gave.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Comparison {
    pub old_sha256: String,
    pub new_sha256: String,
    /// The files with every flag member blanked.
    pub old_blanked_sha256: String,
    pub new_blanked_sha256: String,
    pub old_records: usize,
    pub new_records: usize,
    /// Records whose motion share lies in the rule's band.
    pub in_band: usize,
    /// Records whose flags differ.
    pub flags_differ: usize,
    /// Records the stored measures do not decide under one of the gates (checked by (c) alone).
    pub undecided: usize,
    /// Every way the pair breaks the rule, each with its record's line; empty: it holds.
    pub problems: Vec<String>,
}

impl Comparison {
    pub fn holds(&self) -> bool {
        self.problems.is_empty()
    }
}

/// The line with its flag member's value removed, and that value.
fn blank(line: &str) -> Result<(String, &str), String> {
    if line.matches(FLAG_KEY).count() != 1 {
        return Err(format!("{} flag members", line.matches(FLAG_KEY).count()));
    }
    let start = line.find(FLAG_KEY).unwrap() + FLAG_KEY.len();
    let end = start + line[start..].find('"').ok_or("an unterminated flag")?;
    Ok((format!("{}{}", &line[..start], &line[end..]), &line[start..end]))
}

/// A number member of a record line, as written: a number, or null for one
/// that is not finite (serde_json's), read as NaN.
fn number(line: &str, key: &str) -> Result<f64, String> {
    let pat = format!("\"{key}\":");
    if line.matches(&pat).count() != 1 {
        return Err(format!("{} {key} members", line.matches(&pat).count()));
    }
    let start = line.find(&pat).unwrap() + pat.len();
    let end = start + line[start..].find([',', '}']).ok_or_else(|| format!("an unterminated {key}"))?;
    match &line[start..end] {
        "null" => Ok(f64::NAN),
        s => s.parse::<f64>().map_err(|e| format!("{key} {s}: {e}")),
    }
}

fn flag_of(name: &str) -> Option<BreathingFlag> {
    BreathingFlag::ALL.into_iter().find(|f| f.name() == name)
}

/// Compare an earlier run's record file (`old`) with a later one's (`new`) by the rule.
pub fn compare(old: &[u8], new: &[u8], rule: &Rule) -> Comparison {
    let mut c = Comparison { old_sha256: sha256_hex(old), new_sha256: sha256_hex(new), ..Comparison::default() };
    let (old, new) = match (std::str::from_utf8(old), std::str::from_utf8(new)) {
        (Ok(a), Ok(b)) => (a, b),
        _ => {
            c.problems.push("a file is not UTF-8".into());
            return c;
        }
    };
    let blanked = |text: &str, problems: &mut Vec<String>, which: &str| -> (Vec<(String, String)>, String) {
        let mut lines = Vec::new();
        let mut all = String::new();
        for (i, piece) in text.split_inclusive('\n').enumerate() {
            let (body, end) = piece.strip_suffix('\n').map_or((piece, ""), |b| (b, "\n"));
            match blank(body) {
                Ok((b, flag)) => {
                    all.push_str(&b);
                    all.push_str(end);
                    lines.push((format!("{b}{end}"), flag.to_string()));
                }
                Err(e) => {
                    problems.push(format!("{which} line {}: {e}", i + 1));
                    all.push_str(piece);
                    lines.push((piece.to_string(), String::new()));
                }
            }
        }
        (lines, all)
    };
    let mut problems = Vec::new();
    let (old_lines, old_all) = blanked(old, &mut problems, "earlier run");
    let (new_lines, new_all) = blanked(new, &mut problems, "this run");
    c.old_blanked_sha256 = sha256_hex(old_all.as_bytes());
    c.new_blanked_sha256 = sha256_hex(new_all.as_bytes());
    c.old_records = old_lines.len();
    c.new_records = new_lines.len();
    if c.old_records != c.new_records {
        problems.push(format!("{} records against {}", c.old_records, c.new_records));
    }
    let (old_cfg, new_cfg) = (config(rule.old), config(rule.new));
    for (i, ((ob, of), (nb, nf))) in old_lines.iter().zip(&new_lines).enumerate() {
        let at = i + 1;
        if ob != nb {
            problems.push(format!("line {at}: differs beyond its flag"));
            continue;
        }
        let measures = (number(ob, "fastShare"), number(ob, "motionSnrDb"), number(ob, "quality"));
        let (fast_share, snr, quality) = match measures {
            (Ok(a), Ok(b), Ok(q)) => (a, b, q),
            (a, b, q) => {
                problems.push(format!("line {at}: {:?}", [a.err(), b.err(), q.err()].into_iter().flatten().collect::<Vec<_>>()));
                continue;
            }
        };
        let (Some(old_flag), Some(new_flag)) = (flag_of(of), flag_of(nf)) else {
            problems.push(format!("line {at}: unknown flag \"{of}\" or \"{nf}\""));
            continue;
        };
        let band = rule.in_band(fast_share);
        c.in_band += usize::from(band);
        c.flags_differ += usize::from(old_flag != new_flag);
        let (od, nd) = (flag_decided(&old_cfg, fast_share, snr, quality), flag_decided(&new_cfg, fast_share, snr, quality));
        c.undecided += usize::from(od.is_none() || nd.is_none());
        if let Some(f) = od.filter(|&f| f != old_flag) {
            problems.push(format!("(a) line {at}: the earlier run's flag is {of}, its gate gives {}", f.name()));
        }
        if let Some(f) = nd.filter(|&f| f != new_flag) {
            problems.push(format!("(b) line {at}: this run's flag is {nf}, its gate gives {}", f.name()));
        }
        if (old_flag != new_flag) != band {
            problems.push(format!("(c) line {at}: flags {of} and {nf} at motion share {fast_share}, {} the band", if band { "inside" } else { "outside" }));
        }
    }
    c.problems = problems;
    c
}

/// Both record files of two run directories.
pub fn compare_dirs(old: &Path, new: &Path, rule: &Rule) -> std::io::Result<Vec<(&'static str, Comparison)>> {
    RECORD_FILES.iter().map(|&n| Ok((n, compare(&std::fs::read(old.join(n))?, &std::fs::read(new.join(n))?, rule)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::night::EstimateRecord;

    fn rec(t: f64, fast_share: f64, motion_snr_db: f32, quality: f32, flag: &str) -> EstimateRecord {
        EstimateRecord {
            night_seed: 1000,
            t,
            rate_bpm: 15.25f32 as f64,
            truth_bpm: 15.183478624383564,
            quality: quality as f64,
            motion_snr_db: motion_snr_db as f64,
            echo_snr_db: 11.302226066589355,
            fast_share,
            flag: flag.into(),
            distance_m: 1.6200000047683716,
            truth_chest_snr_db: 11.66715546491498,
            position: "LeftLateral".into(),
            stage: None,
            events: vec!["sigh".into()],
            shift_in_window: false,
        }
    }

    /// The records as vigil_breathing_validate writes them.
    fn jsonl(recs: &[EstimateRecord]) -> Vec<u8> {
        let mut out = Vec::new();
        for r in recs {
            serde_json::to_writer(&mut out, r).unwrap();
            out.push(b'\n');
        }
        out
    }

    fn rule() -> Rule {
        Rule::new(REGEN2_GATE, Gate { max_fast_share: 0.10, ..REGEN2_GATE }).unwrap()
    }

    /// Records outside the band: no motion (ok under both), and too much (motion under both).
    fn outside() -> Vec<EstimateRecord> {
        vec![rec(30.0, 0.0, 20.5, 6.0, "ok"), rec(40.0, 0.4, 20.5, 6.0, "motion"), rec(50.0, 0.0, 9.0, 6.0, "lowSignal"), rec(60.0, 0.0, 20.5, 1.5, "irregular")]
    }

    #[test]
    fn an_identical_pair_holds() {
        let a = jsonl(&outside());
        let c = compare(&a, &a, &rule());
        assert!(c.holds(), "{:?}", c.problems);
        assert_eq!((c.old_records, c.in_band, c.flags_differ, c.undecided), (4, 0, 0, 0));
        assert_eq!(c.old_sha256, c.new_sha256);
        assert_eq!(c.old_blanked_sha256, c.new_blanked_sha256);
        assert_ne!(c.old_sha256, c.old_blanked_sha256);
    }

    /// The change the rule predicts: records in the band go from motion to the
    /// flag the rest of the gate gives.
    #[test]
    fn flags_that_change_in_the_band_as_the_gates_say_hold() {
        let mut old = outside();
        old.extend([rec(70.0, 0.05, 20.5, 6.0, "motion"), rec(80.0, 0.10, 9.0, 6.0, "motion"), rec(90.0, 0.0025, 20.5, 1.5, "motion")]);
        let mut new = old.clone();
        for (r, f) in new[4..].iter_mut().zip(["ok", "lowSignal", "irregular"]) {
            r.flag = f.into();
        }
        let c = compare(&jsonl(&old), &jsonl(&new), &rule());
        assert!(c.holds(), "{:?}", c.problems);
        assert_eq!((c.old_records, c.in_band, c.flags_differ, c.undecided), (7, 3, 3, 0));
        assert_ne!(c.old_sha256, c.new_sha256);
        assert_eq!(c.old_blanked_sha256, c.new_blanked_sha256);
    }

    /// Any other difference stops it: a number, by its last digit.
    #[test]
    fn a_planted_change_in_a_number_fails() {
        let old = jsonl(&outside());
        let key = b"\"truthBpm\":";
        let at = old.windows(key.len()).position(|w| w == key).unwrap() + key.len();
        let last = at + old[at..].iter().position(|&b| b == b',').unwrap() - 1;
        let mut new = old.clone();
        new[last] = if old[last] == b'9' { b'8' } else { old[last] + 1 };
        assert!(old[last].is_ascii_digit() && new != old);
        let c = compare(&old, &new, &rule());
        assert!(!c.holds());
        assert_eq!(c.problems, vec!["line 1: differs beyond its flag".to_string()]);
        assert_ne!(c.old_blanked_sha256, c.new_blanked_sha256);
    }

    /// A flag that changes outside the band fails (b) and (c); one that does
    /// not change inside it fails them too.
    #[test]
    fn a_planted_flag_change_outside_the_band_fails() {
        let old = outside();
        let mut new = old.clone();
        new[0].flag = "irregular".into();
        let c = compare(&jsonl(&old), &jsonl(&new), &rule());
        assert!(!c.holds());
        assert!(c.problems.iter().any(|p| p.starts_with("(b) line 1")) && c.problems.iter().any(|p| p.starts_with("(c) line 1")), "{:?}", c.problems);
        let mut old = outside();
        old.push(rec(70.0, 0.05, 20.5, 6.0, "motion"));
        let c = compare(&jsonl(&old), &jsonl(&old), &rule());
        assert!(c.problems.iter().any(|p| p.starts_with("(b) line 5")) && c.problems.iter().any(|p| p.starts_with("(c) line 5")), "{:?}", c.problems);
    }

    /// A flag the earlier run's own gate does not give fails (a).
    #[test]
    fn an_earlier_flag_its_gate_does_not_give_fails() {
        let mut old = outside();
        old[0].flag = "lowSignal".into();
        let mut new = outside();
        new[0].flag = "lowSignal".into();
        let c = compare(&jsonl(&old), &jsonl(&new), &rule());
        assert!(c.problems.iter().any(|p| p.starts_with("(a) line 1")) && c.problems.iter().any(|p| p.starts_with("(b) line 1")), "{:?}", c.problems);
    }

    /// A modulation SNR stored as exactly 15.0 may have been just below 15 dB:
    /// the record is checked by (c) alone, and counted.
    #[test]
    fn a_measure_rounded_onto_its_threshold_is_checked_by_c_alone() {
        let old = vec![rec(30.0, 0.05, 15.0, 6.0, "motion")];
        for f in ["ok", "lowSignal"] {
            let mut new = old.clone();
            new[0].flag = f.into();
            let c = compare(&jsonl(&old), &jsonl(&new), &rule());
            assert!(c.holds(), "{f}: {:?}", c.problems);
            assert_eq!((c.in_band, c.flags_differ, c.undecided), (1, 1, 1));
        }
        let c = compare(&jsonl(&old), &jsonl(&old), &rule());
        assert!(c.problems.iter().any(|p| p.starts_with("(c) line 1")), "unchanged in the band still fails (c): {:?}", c.problems);
    }

    #[test]
    fn the_stored_measures_decide_the_flag_except_on_a_threshold() {
        let cfg = config(Gate { max_fast_share: 0.10, ..REGEN2_GATE });
        let below = f32::from_bits(15.0f32.to_bits() - 1) as f64;
        let above = f32::from_bits(15.0f32.to_bits() + 1) as f64;
        assert_eq!(flag_decided(&cfg, 0.0, below, 6.0), Some(BreathingFlag::LowSignal));
        assert_eq!(flag_decided(&cfg, 0.0, above, 6.0), Some(BreathingFlag::Ok));
        assert_eq!(flag_decided(&cfg, 0.0, 15.0, 6.0), None);
        assert_eq!(flag_decided(&cfg, 0.0, 20.5, 2.0), None, "quality on its threshold");
        assert_eq!(flag_decided(&cfg, 0.0, 9.0, 2.0), Some(BreathingFlag::LowSignal), "the modulation decides first");
        assert_eq!(flag_decided(&cfg, 0.5, 15.0, 2.0), Some(BreathingFlag::Motion), "motion is judged first");
        assert_eq!(flag_decided(&cfg, 0.0, f64::NAN, 6.0), Some(BreathingFlag::LowSignal));
        assert_eq!(flag_decided(&cfg, 0.0, f64::INFINITY, 6.0), None, "an f32 infinity may be a large finite f64");
        assert_eq!(flag_decided(&cfg, 0.0, 20.123, 6.0), Some(BreathingFlag::Ok), "not an f32 value: as it is");
        // Off thresholds (−∞) are never straddled.
        let open = config(Gate::OPEN);
        assert_eq!(flag_decided(&open, 0.0, -50.0, 0.5), Some(BreathingFlag::Ok));
        assert_eq!(flag_decided(&open, 0.0, -50.0, 0.0), None, "a stored 0 may be the rounding of a value just below a threshold of 0");
    }

    #[test]
    fn a_malformed_pair_fails() {
        let a = jsonl(&outside());
        let short = a[..a.len() - 1 - String::from_utf8(a.clone()).unwrap().lines().last().unwrap().len()].to_vec();
        let c = compare(&a, &short, &rule());
        assert!(c.problems.contains(&"4 records against 3".to_string()), "{:?}", c.problems);
        let text = String::from_utf8(a.clone()).unwrap();
        let no_flag = text.replacen("\"flag\":\"ok\",", "", 1).into_bytes();
        assert!(compare(&a, &no_flag, &rule()).problems.iter().any(|p| p.contains("0 flag members")));
        let two = text.replacen("\"flag\":\"ok\"", "\"flag\":\"ok\",\"flag\":\"ok\"", 1).into_bytes();
        assert!(compare(&a, &two, &rule()).problems.iter().any(|p| p.contains("2 flag members")));
        assert!(!compare(&a, b"\xff\n", &rule()).holds());
    }

    #[test]
    fn the_rule_takes_gates_that_differ_only_in_a_larger_motion_share() {
        assert!(Rule::new(REGEN2_GATE, Gate { max_fast_share: 0.10, ..REGEN2_GATE }).is_ok());
        assert!(Rule::new(REGEN2_GATE, REGEN2_GATE).is_err());
        assert!(Rule::new(Gate { max_fast_share: 0.10, ..REGEN2_GATE }, REGEN2_GATE).is_err());
        assert!(Rule::new(REGEN2_GATE, Gate { min_quality: 3.0, max_fast_share: 0.10, ..REGEN2_GATE }).is_err());
        let r = rule();
        assert!(!r.in_band(0.0) && r.in_band(0.0025) && r.in_band(0.10) && !r.in_band(0.1025) && !r.in_band(f64::NAN));
        // This build's gate against the regen-2 run's (e2a35653's 0.10 until the gate is frozen
        // again; a frozen gate that differs otherwise has no comparison with regen-2's records).
        let this = Gate { min_motion_snr_db: GATE_MIN_MOTION_SNR_DB, min_quality: GATE_MIN_QUALITY, max_fast_share: GATE_MAX_FAST_SHARE };
        match Rule::regen2_against_this_build() {
            Ok(r) => assert_eq!((r.old, r.new), (REGEN2_GATE, this)),
            Err(_) => assert!(Rule::new(REGEN2_GATE, this).is_err()),
        }
        assert_eq!(REGEN2_RECORDS_SHA256.map(|p| p.0), RECORD_FILES);
    }
}

//! The time each recording's resident spent in the strips an exit zone
//! gained when it came to cover the doorway's reveal, and the door alerts
//! the care rules raise on the recorded truth with the zone now and with the
//! zone before (vigil_wing::exit_strips).
//!
//!   vigil_exit_strips R.json[.gz] [R2.json ...]
//!   vigil_exit_strips --check      the self-test (synthetic tracks on today's apartment)
//!
//! Prints one line per recording (its path, its file's sha256, the
//! apartment, the time in each door's gained strips, all and at night, and
//! both alert lists). Exits 1 if any recording's door alerts differ between
//! the two zones, 2 on a usage or read error.

use sha2::{Digest, Sha256};
use std::path::Path;
use vigil_wing::exit_strips;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--check"] {
        match exit_strips::self_check() {
            Ok(()) => {
                println!("vigil_exit_strips --check: ok");
                return;
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1)
            }
        }
    }
    if args.is_empty() || args.iter().any(|a| a.starts_with('-')) {
        eprintln!("usage: vigil_exit_strips R.json[.gz] [R2.json ...] | --check");
        std::process::exit(2);
    }
    let fail = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(2)
    };
    let mut differ = 0;
    for f in &args {
        let path = Path::new(f);
        let bytes = std::fs::read(path).unwrap_or_else(|e| fail(format!("{f}: {e}")));
        let sha = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect::<String>();
        let rec = vigil_contract::fixtures::read_recording(path).unwrap_or_else(|e| fail(e.to_string()));
        if !(rec.meta.frame_rate_hz > 0.0) {
            fail(format!("{f}: no frame rate"));
        }
        let track = exit_strips::track_of(&rec).unwrap_or_else(|e| fail(format!("{f}: {e}")));
        let plan = exit_strips::plan_of(&rec).unwrap_or_else(|e| fail(format!("{f}: {e}")));
        let r = exit_strips::measure(&rec.layout, &plan, 1.0 / rec.meta.frame_rate_hz, &track).unwrap_or_else(|e| fail(format!("{f}: {e}")));
        let apartment = rec.meta.apartment.as_ref().map_or_else(|| rec.meta.id.clone(), |a| a.id.clone());
        let strips: Vec<String> = r
            .per_exit
            .iter()
            .map(|s| format!("{}: {} frames {:.1} s, at night {} frames {:.1} s", s.door_id, s.frames, s.seconds, s.night_frames, s.night_seconds))
            .collect();
        println!(
            "{f} sha256 {sha} | {apartment}, wander risk {}, {} frames from {:.0} s after midnight | gained strips: {} | door alerts now {:?}, before {:?}: {}",
            plan.care.wander_risk,
            r.samples,
            rec.meta.start_clock_s,
            strips.join("; "),
            r.alerts_now,
            r.alerts_before,
            if r.identical() { "identical" } else { "DIFFER" }
        );
        differ += usize::from(!r.identical());
    }
    if differ > 0 {
        eprintln!("{differ} recording(s) whose door alerts differ between the two zones");
        std::process::exit(1);
    }
}

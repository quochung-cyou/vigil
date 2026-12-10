//! The night check's motion rule (vigil_wing::motion) on apartment
//! recordings at full detail, outside a run: every frame-to-frame move of
//! the resident's pelvis beyond their own walking speed (vigil-day roster),
//! and of the walking aid beyond its recorded mover, or where that mover
//! could not have it (`motion::walker_faults`), and of a door's angle beyond
//! the door's rate (`motion::door_faults`); and the walker's footprint, and
//! a walking resident's body, in the recording's walls and furniture
//! (`motion::footprint_faults`, N-05).
//!
//!   vigil_motion_check R.json[.gz] [R2.json ...]
//!
//! Prints each fault and a count per recording; exits 1 if any recording
//! has a fault, 2 on a usage or read error.

use std::path::PathBuf;
use vigil_wing::motion;

fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    if files.is_empty() || files.iter().any(|f| f.starts_with('-')) {
        eprintln!("usage: vigil_motion_check R.json[.gz] [R2.json ...]");
        std::process::exit(2);
    }
    let roster = vigil_day::residents::roster();
    let mut faults = 0;
    for f in &files {
        let rec = vigil_world::robot_stream::read_recording(&PathBuf::from(f)).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(2)
        });
        let Some(profile) = motion::apartment_number(&rec).and_then(|n| roster.iter().find(|p| p.number == n)) else {
            eprintln!("{f}: not an apartment recording (meta id {})", rec.meta.id);
            std::process::exit(2)
        };
        let pelvis = motion::pelvis_faults(&rec, profile.walk_speed_m_s);
        let mut walker = motion::walker_faults(&rec, profile.walk_speed_m_s);
        walker.extend(motion::parked_robot_faults(&rec));
        walker.extend(motion::footprint_faults(&rec, &rec.layout));
        let doors = motion::door_faults(&rec);
        for m in pelvis.iter().chain(&walker).chain(&doors) {
            println!("{f}: {}", m.line());
        }
        println!(
            "{f}: {} pelvis, {} walker and {} door fault(s) in {} frames (resident {}, walking {:.2} m/s)",
            pelvis.len(),
            walker.len(),
            doors.len(),
            rec.frames.len(),
            profile.number,
            profile.walk_speed_m_s
        );
        faults += pelvis.len() + walker.len() + doors.len();
    }
    if faults > 0 {
        std::process::exit(1);
    }
}

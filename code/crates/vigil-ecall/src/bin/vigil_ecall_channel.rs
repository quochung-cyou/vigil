//! The E-Call channel maps' storage (vigil_ecall::link, its one table `CHANNEL_RUNS`): the full
//! FDTD set, four door sets, is not in git; tools/radio/SHA256SUMS pins it, and
//! fixtures/radio/ecall_channel_extract.json holds the windows the tests read, cut from it.
//!
//! usage: vigil_ecall_channel --check-full [DIR]     every file of the full set against SHA256SUMS:
//!                                                   prints each file that is missing, differs or is
//!                                                   not listed; exit 1 if any
//!        vigil_ecall_channel --sums DIR             print SHA256SUMS lines for the full set at DIR
//!        vigil_ecall_channel --extract DIR --out F  write the extract of the full set at DIR to F
//!        vigil_ecall_channel --check-extract [F]    F (default the committed extract) loads, its windows
//!                                                   match their sha256 and the committed manifests; with
//!                                                   the full set present, they equal its cells
//!
//! DIR holds the four runs of `link::CHANNEL_RUNS` (tools/radio/solve_sets.sh writes them to
//! code/target-devices/out); without DIR,
//! `$VIGIL_ECALL_CHANNEL` names it (`link::full_set_dir()`; there is no default location).

use std::path::{Path, PathBuf};
use vigil_ecall::link::{check_full_set, extract, full_set_dir, repo_root, sums_of_full_set, Channel, Extract, FullSet, CHANNEL_EXTRACT};

fn fail(msg: &str) -> ! {
    eprintln!("vigil_ecall_channel: {msg}");
    std::process::exit(1)
}

/// The full set at DIR, or the one `$VIGIL_ECALL_CHANNEL` names, every run's directory present.
fn full_arg(args: &[String]) -> FullSet {
    FullSet::named_from(args.get(2).map(PathBuf::from).or_else(full_set_dir)).unwrap_or_else(|e| fail(&e))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("--check-full") => {
            let full = full_arg(&args);
            let problems = check_full_set(&full).unwrap_or_else(|e| fail(&e));
            for p in &problems {
                println!("PROBLEM {p}");
            }
            println!("check-full {}: {}", full.base.display(), if problems.is_empty() { "OK" } else { "FAIL" });
            std::process::exit(if problems.is_empty() { 0 } else { 1 });
        }
        Some("--sums") => print!("{}", sums_of_full_set(&full_arg(&args)).unwrap_or_else(|e| fail(&e))),
        Some("--extract") => {
            let full = full_arg(&args);
            let base = &full.base;
            let out = args.iter().position(|a| a == "--out").and_then(|i| args.get(i + 1)).unwrap_or_else(|| fail("--out FILE"));
            let x = extract(&full).unwrap_or_else(|e| fail(&e));
            let mut text = serde_json::to_string_pretty(&x).unwrap_or_else(|e| fail(&e.to_string()));
            text.push('\n');
            if let Some(d) = Path::new(out).parent() {
                std::fs::create_dir_all(d).unwrap_or_else(|e| fail(&format!("{}: {e}", d.display())));
            }
            std::fs::write(out, text).unwrap_or_else(|e| fail(&format!("{out}: {e}")));
            println!("wrote {out}: {} windows of {}", x.windows.len(), base.display());
        }
        Some("--check-extract") => {
            let path = args.get(2).map(PathBuf::from).unwrap_or_else(|| repo_root().join(CHANNEL_EXTRACT));
            Channel::load_extract(&path).unwrap_or_else(|e| fail(&e));
            let have: Extract = serde_json::from_slice(&std::fs::read(&path).unwrap_or_else(|e| fail(&e.to_string()))).unwrap_or_else(|e| fail(&e.to_string()));
            match full_set_dir() {
                Some(base) => {
                    let full = FullSet::named_from(Some(base)).unwrap_or_else(|e| fail(&e));
                    let fresh = extract(&full).unwrap_or_else(|e| fail(&e));
                    let same = serde_json::to_value(&fresh.windows).ok() == serde_json::to_value(&have.windows).ok();
                    println!("check-extract {}: {} (against the full set at {})", path.display(), if same { "OK" } else { "FAIL" }, full.base.display());
                    std::process::exit(if same { 0 } else { 1 });
                }
                None => println!("check-extract {}: OK (sha256 links only: no full set named, VIGIL_ECALL_CHANNEL unset)", path.display()),
            }
        }
        _ => {
            eprintln!("usage: vigil_ecall_channel --check-full [DIR] | --sums DIR | --extract DIR --out FILE | --check-extract [FILE]");
            std::process::exit(2)
        }
    }
}

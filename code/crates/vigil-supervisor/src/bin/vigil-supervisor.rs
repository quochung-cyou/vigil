//! The supervisor process.
//!
//! usage: vigil-supervisor --plan PLAN.json [--ns DIR] [--status-file FILE]
//!        vigil-supervisor --plan PLAN.json --print-qnx-startup   the image's startup lines
//!        vigil-supervisor --plan PLAN.json --check               validate the plan
//!
//! On QNX the supervisor itself is started from the image's startup script as
//! `on --critical -p 60f -C 3 vigil-supervisor --plan …` [D]: highest priority
//! of the product, its own CPU, and critical, so that if it ever dies the
//! system goes down and the hardware watchdog reboots it into a known state.

use std::path::PathBuf;
use std::time::Duration;
use vigil_supervisor::{qnx_startup_line, Plan, Supervisor};

fn arg(name: &str) -> Option<String> {
    let mut it = std::env::args();
    while let Some(a) = it.next() {
        if a == name {
            return it.next();
        }
    }
    None
}

fn main() {
    let plan_path = PathBuf::from(arg("--plan").unwrap_or_else(|| {
        eprintln!("vigil-supervisor: --plan PLAN.json is required");
        std::process::exit(2)
    }));
    let plan = Plan::load(&plan_path).unwrap_or_else(|e| {
        eprintln!("vigil-supervisor: {e}");
        std::process::exit(2)
    });
    if std::env::args().any(|a| a == "--check") {
        println!("check: OK ({} processes)", plan.processes.len());
        return;
    }
    if std::env::args().any(|a| a == "--print-qnx-startup") {
        for s in &plan.processes {
            println!("{}", qnx_startup_line(s));
        }
        return;
    }
    let ns = arg("--ns").map(PathBuf::from);
    let status_file = arg("--status-file").map(PathBuf::from);
    let mut sup = Supervisor::new(plan, ns);
    let mut n = 0u64;
    loop {
        sup.poll();
        n += 1;
        if let Some(f) = &status_file {
            if n % 50 == 0 {
                let tmp = f.with_extension("tmp");
                if std::fs::write(&tmp, serde_json::to_vec_pretty(&sup.status()).unwrap()).is_ok() {
                    let _ = std::fs::rename(&tmp, f);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

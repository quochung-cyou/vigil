//! The E-Call receiver process on the Room Compute Unit.
//!
//! usage: ecall-node --pairings FILE --state FILE [--radio FILE] [--ns DIR]
//!
//! `--pairings`: the site's pendant pairings (JSON list of `Pairing`), written at
//! onboarding when each pendant is paired at its dock; mode 0600, it holds the keys.
//! `--state`: each pendant's last accepted counter (service::CounterStore), so a
//! recorded frame is not accepted again after a restart.
//! `--radio`: the receiver modem's own carrier correction (service::RadioStore),
//! `{"receiverCorrectionSteps": N}`: written at install from the unit's factory
//! record [D], then kept as the discipline moves it, so a restart never puts the
//! modem back on another word than the one its pendants follow. Without it the
//! modem runs uncorrected until disciplined, and nothing is kept.
//! Any other flag is refused (vigil_ecall::cli).

use vigil_ecall::cli;
use vigil_ecall::receiver::Pairing;
use vigil_ecall::service::{serve, CounterStore, EcallNode, EcallService, RadioStore};

fn main() {
    let cli::Args { pairings: file, state, radio, ns } = cli::or_exit("ecall-node", cli::parse(&cli::args()));
    let fail = |e: &dyn std::fmt::Display| -> ! {
        eprintln!("ecall-node: {}: {e}", file.display());
        std::process::exit(2)
    };
    let pairings: Vec<Pairing> = serde_json::from_slice(&std::fs::read(&file).unwrap_or_else(|e| fail(&e))).unwrap_or_else(|e| fail(&e));
    let (store, kept) = CounterStore::open(&state).unwrap_or_else(|e| {
        eprintln!("ecall-node: {e}");
        std::process::exit(2)
    });
    eprintln!("ecall-node: {} pendant(s) paired, {} counter(s) resumed from {}", pairings.len(), kept.len(), state.display());
    let node = EcallNode::with_store(pairings, 0.0, store, kept);
    let svc = match radio {
        Some(f) => {
            let (radio, kept) = RadioStore::open(&f).unwrap_or_else(|e| {
                eprintln!("ecall-node: {e}");
                std::process::exit(2)
            });
            let steps = kept.map_or(0, |k| k.receiver_correction_steps);
            if kept.is_none() {
                eprintln!("ecall-node: {}: no receiver correction kept yet; the modem runs uncorrected until disciplined", f.display());
            }
            EcallService::new(node, steps, Some(radio))
        }
        None => EcallService::from(node),
    };
    if let Err(e) = serve(svc, ns.as_deref()) {
        eprintln!("ecall-node: {e}");
        std::process::exit(1);
    }
}

//! The two-way audio process (room node or robot).
//!
//! usage: audio-node [--family-calls] [--ns DIR]
//!
//! `--family-calls` is set from the resident's care plan (consent to family
//! calls); without it family calls are refused. Any other flag is refused
//! (vigil_audio::cli).

use vigil_audio::cli;
use vigil_audio::service::{serve, AudioNode};
use vigil_audio::session::CarePlanConsent;

fn main() {
    let args = cli::or_exit("audio-node", cli::parse(&cli::args()));
    let consent = CarePlanConsent { family_calls: args.family_calls, ..CarePlanConsent::default() };
    if let Err(e) = serve(AudioNode::new(consent), args.ns.as_deref()) {
        eprintln!("audio-node: {e}");
        std::process::exit(1);
    }
}

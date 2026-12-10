//! The room-node runtime and the producer that feeds it, waited for together
//! within a bound. Shared by the tests that push frames into the feed
//! service: vigil-nodes tests/runtime.rs (through common), and, included by
//! path, vigil-room tests/site_outbox.rs and vigil-world tests/camera_runtime.rs.
//!
//! The feed service never drops its senders (src/sources.rs `serve_feed`:
//! serve::serve loops for ever once attached), so the runtime's sources end
//! only when a producer pushes `SensorFrame::End`. A test that ran the
//! runtime and then joined its producer hung when the producer panicked
//! before End: the runtime waited for ever, and the join that would have
//! shown the panic was never reached. Here both run on threads of their own,
//! and the test sees whichever ends first.

use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// How long a producer and its runtime may take together. Not a timing
/// claim: only a stuck run meets it. The slowest of these runs is
/// vigil-world's 20 camera frames through perception across the bus; its
/// whole test binary (which also renders the frames and runs them
/// in-process) took at most 147 s in 243 verify logs on the development
/// host. This is 4 times that.
pub const BOUND: Duration = Duration::from_secs(600);

enum Ended<T> {
    Producer(thread::Result<()>),
    Runtime(thread::Result<T>),
}

/// [`run_within`] at [`BOUND`].
pub fn run<T: Send + 'static>(producer: impl FnOnce() + Send + 'static, runtime: impl FnOnce() -> T + Send + 'static) -> T {
    run_within(BOUND, producer, runtime)
}

/// Run `producer` and `runtime` each on its own thread, and return what
/// `runtime` returned once both have ended. A panic in either fails the
/// caller with that panic as soon as it happens (the other is left running);
/// if they have not both ended within `bound`, the caller fails, naming the
/// side that has not ended.
pub fn run_within<T: Send + 'static>(
    bound: Duration,
    producer: impl FnOnce() + Send + 'static,
    runtime: impl FnOnce() -> T + Send + 'static,
) -> T {
    let deadline = Instant::now() + bound;
    let (tx, rx) = mpsc::channel();
    let producer_tx = tx.clone();
    thread::spawn(move || drop(producer_tx.send(Ended::Producer(panic::catch_unwind(AssertUnwindSafe(producer))))));
    thread::spawn(move || drop(tx.send(Ended::Runtime(panic::catch_unwind(AssertUnwindSafe(runtime))))));
    let (mut produced, mut out) = (false, None);
    while !produced || out.is_none() {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Ended::Producer(Ok(()))) => produced = true,
            Ok(Ended::Runtime(Ok(t))) => out = Some(t),
            Ok(Ended::Producer(Err(p)) | Ended::Runtime(Err(p))) => panic::resume_unwind(p),
            Err(_) => panic!("{} did not end within {bound:?}", if produced { "the runtime" } else { "the producer" }),
        }
    }
    out.expect("the runtime ended")
}

//! The supervisor against real child processes on the Linux IPC backend:
//! start, liveness, a crash, a hang, and giving up on a non-critical process.

use std::time::{Duration, Instant};
use vigil_supervisor::{Plan, Policy, Spec, State, Supervisor};

fn spec(name: &str, critical: bool) -> Spec {
    Spec {
        name: name.into(),
        path: env!("CARGO_BIN_EXE_vigil-supervisor-testnode").into(),
        args: vec!["--name".into(), name.into()],
        service: Some(name.into()),
        priority: 20,
        policy: Policy::Rr,
        cpus: vec![],
        critical,
        heartbeat_ms: 100,
        timeout_ms: 400,
        max_restarts: 2,
        window_s: 60,
        rationale: String::new(),
    }
}

fn run_until(sup: &mut Supervisor, limit: Duration, mut done: impl FnMut(&Supervisor) -> bool) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < limit {
        sup.poll();
        if done(sup) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn restarts_a_crashed_and_a_hung_node_and_gives_up_on_a_flapping_one() {
    let ns = std::env::temp_dir().join(format!("vigil-sup-ns-{}", std::process::id()));
    std::fs::create_dir_all(&ns).unwrap();
    let plan = Plan { processes: vec![spec("alarm-path", true), spec("helper", false)] };
    plan.validate().unwrap();
    let mut sup = Supervisor::new(plan, Some(ns.clone()));

    // Both start and answer liveness.
    assert!(run_until(&mut sup, Duration::from_secs(10), |s| s.status().iter().all(|p| p.state == State::Running)), "{:?}", sup.status());

    // A crash: killed, detected, restarted with a new pid.
    let pid0 = sup.status()[0].pid.unwrap();
    assert!(sup.inject_kill("alarm-path"));
    assert!(run_until(&mut sup, Duration::from_secs(10), |s| {
        let p = &s.status()[0];
        p.state == State::Running && p.pid.is_some() && p.pid != Some(pid0)
    }));
    assert_eq!(sup.status()[0].restarts, 1);

    // A hang: the node stops replying; the watchdog notices within its timeout and restarts it.
    std::fs::write(ns.join("hang-alarm-path"), b"").unwrap();
    let pid1 = sup.status()[0].pid.unwrap();
    let t_hang = Instant::now();
    assert!(run_until(&mut sup, Duration::from_secs(10), |s| s.status()[0].pid != Some(pid1)));
    let detected = t_hang.elapsed();
    std::fs::remove_file(ns.join("hang-alarm-path")).unwrap();
    assert!(detected < Duration::from_millis(100 + 400 + 1500), "hang handled in {detected:?}");
    assert!(run_until(&mut sup, Duration::from_secs(10), |s| s.status()[0].state == State::Running));

    // A non-critical process that keeps dying is given up after max_restarts (2) in its window.
    for _ in 0..3 {
        assert!(run_until(&mut sup, Duration::from_secs(20), |s| s.status()[1].state == State::Running || s.status()[1].state == State::GaveUp));
        sup.inject_kill("helper");
        assert!(run_until(&mut sup, Duration::from_secs(5), |s| !matches!(s.status()[1].state, State::Running)));
    }
    assert!(run_until(&mut sup, Duration::from_secs(20), |s| s.status()[1].state == State::GaveUp), "{:?}", sup.status()[1]);
    // The critical one is unaffected.
    assert_eq!(sup.status()[0].state, State::Running);
    sup.shutdown();
}

//! Safety supervisor and watchdog for the Vigil node processes
//! (PLAN section 16: "Safety supervisor on its own CPU cluster at the highest
//! priority, as a watchdog that can restart services"; docs/devices/SUPERVISOR.md).
//!
//! - Starts every process of a plan at its scheduling priority, policy and
//!   CPU affinity. On QNX through the `on` utility (`on -p <prio><f|r|o> -C
//!   <cpu> cmd`, QNX 8.0 utilities reference); on Linux the processes start
//!   with the default policy (development hosts) and the plan records that.
//! - Checks each process's liveness by a message-passing round trip to its
//!   service name: any reply means its receive loop is running. A process
//!   that exits, or does not reply within its timeout, is stopped (SIGTERM,
//!   then SIGKILL after 1 s) and started again with exponential backoff.
//! - A `critical` process (the alarm path) is restarted forever; any other
//!   process is given up after `max_restarts` within `window_s`, and reported.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    Fifo,
    Rr,
    Other,
}

impl Policy {
    fn qnx_letter(self) -> char {
        match self {
            Policy::Fifo => 'f',
            Policy::Rr => 'r',
            Policy::Other => 'o',
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spec {
    pub name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    /// Service name answering liveness round trips (None: exit monitoring only).
    pub service: Option<String>,
    pub priority: u8,
    pub policy: Policy,
    /// CPU indices (QNX `on -C`); empty = any.
    #[serde(default)]
    pub cpus: Vec<u8>,
    /// Restarted forever (the alarm path), never given up.
    #[serde(default)]
    pub critical: bool,
    pub heartbeat_ms: u64,
    pub timeout_ms: u64,
    #[serde(default = "default_max_restarts")]
    pub max_restarts: u32,
    #[serde(default = "default_window")]
    pub window_s: u64,
    /// Why this priority (kept with the plan, shown on the System page).
    #[serde(default)]
    pub rationale: String,
}

fn default_max_restarts() -> u32 {
    10
}
fn default_window() -> u64 {
    600
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub processes: Vec<Spec>,
}

impl Plan {
    pub fn load(path: &Path) -> Result<Plan, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let plan: Plan = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        plan.validate()?;
        Ok(plan)
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut names = std::collections::HashSet::new();
        for s in &self.processes {
            if !names.insert(&s.name) {
                return Err(format!("{}: listed twice", s.name));
            }
            if s.priority == 0 || s.priority > 254 {
                return Err(format!("{}: priority {} outside 1..=254", s.name, s.priority));
            }
            if s.service.is_some() && s.timeout_ms <= s.heartbeat_ms {
                return Err(format!("{}: timeout must exceed the heartbeat period", s.name));
            }
        }
        Ok(())
    }
}

/// The command line that starts `spec` on this OS.
pub fn command_for(spec: &Spec, ns: Option<&Path>) -> Command {
    let mut args: Vec<String> = spec.args.clone();
    if let Some(d) = ns {
        args.push("--ns".into());
        args.push(d.display().to_string());
    }
    if cfg!(target_os = "nto") || cfg!(target_os = "qnx") {
        let mut c = Command::new("on");
        c.arg("-p").arg(format!("{}{}", spec.priority, spec.policy.qnx_letter()));
        for cpu in &spec.cpus {
            c.arg("-C").arg(cpu.to_string());
        }
        c.arg(&spec.path).args(&args);
        c
    } else {
        let mut c = Command::new(&spec.path);
        c.args(&args);
        c
    }
}

/// The QNX startup-script line for `spec` (used to generate the image's post-start snippet).
pub fn qnx_startup_line(spec: &Spec) -> String {
    let mut s = format!("on -d -p {}{}", spec.priority, spec.policy.qnx_letter());
    for cpu in &spec.cpus {
        s.push_str(&format!(" -C {cpu}"));
    }
    s.push_str(&format!(" {}", spec.path.display()));
    for a in &spec.args {
        s.push_str(&format!(" {a}"));
    }
    s
}

/// One liveness round trip to `service`, bounded by `timeout`. Any reply counts:
/// it proves the process is in its receive loop.
pub fn ping(service: &str, ns: Option<&Path>, timeout: Duration) -> Result<Duration, String> {
    let (tx, rx) = mpsc::channel();
    let service = service.to_string();
    let ns = ns.map(Path::to_path_buf);
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let r = (|| -> std::io::Result<()> {
            let mut c = match &ns {
                Some(d) => vigil_ipc::Client::open_in(d, &service)?,
                None => vigil_ipc::Client::open(&service)?,
            };
            let mut reply = Vec::new();
            // A one-byte probe: every Vigil service replies to any message, valid or not.
            c.send(&[0u8], &mut reply)
        })();
        let _ = tx.send(r.map(|_| t0.elapsed()).map_err(|e| e.to_string()));
    });
    match rx.recv_timeout(timeout) {
        Ok(r) => r,
        Err(_) => Err(format!("no reply within {} ms", timeout.as_millis())),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum State {
    Starting,
    Running,
    Backoff { until_ms: u64 },
    GaveUp,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Status {
    pub name: String,
    pub state: State,
    pub pid: Option<u32>,
    pub restarts: u32,
    pub last_failure: Option<String>,
    pub last_rtt_us: Option<u64>,
}

struct Proc {
    spec: Spec,
    child: Option<Child>,
    started: Option<Instant>,
    next_heartbeat: Instant,
    restarts: VecDeque<Instant>,
    total_restarts: u32,
    backoff: Duration,
    retry_at: Option<Instant>,
    gave_up: bool,
    last_failure: Option<String>,
    last_rtt: Option<Duration>,
}

/// First restart delay and its cap [D]: 100 ms (the alarm path is back within
/// the 2 s alarm budget, PLAN section 4.5), doubling to 5 s for critical
/// processes and 30 s for the others.
pub const BACKOFF_FIRST: Duration = Duration::from_millis(100);
pub const BACKOFF_CAP_CRITICAL: Duration = Duration::from_secs(5);
pub const BACKOFF_CAP: Duration = Duration::from_secs(30);
/// Time a new process gets to attach its service name: until its first reply, a failed
/// liveness check inside this window means "not attached yet", not "hung" [D].
pub const STARTUP_GRACE: Duration = Duration::from_secs(3);

pub struct Supervisor {
    procs: Vec<Proc>,
    ns: Option<PathBuf>,
    t0: Instant,
    pub log: Vec<String>,
}

fn stop(child: &mut Child) {
    // SIGTERM first, so a node can close its service name cleanly.
    #[cfg(unix)]
    unsafe {
        libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
    }
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
}

impl Supervisor {
    pub fn new(plan: Plan, ns: Option<PathBuf>) -> Supervisor {
        let now = Instant::now();
        let procs = plan
            .processes
            .into_iter()
            .map(|spec| Proc {
                spec,
                child: None,
                started: None,
                next_heartbeat: now,
                restarts: VecDeque::new(),
                total_restarts: 0,
                backoff: BACKOFF_FIRST,
                retry_at: Some(now),
                gave_up: false,
                last_failure: None,
                last_rtt: None,
            })
            .collect();
        Supervisor { procs, ns, t0: now, log: Vec::new() }
    }

    fn note(&mut self, s: String) {
        eprintln!("vigil-supervisor: {s}");
        self.log.push(s);
    }

    /// One supervision pass; call it every few tens of milliseconds.
    pub fn poll(&mut self) {
        let now = Instant::now();
        for i in 0..self.procs.len() {
            // Start or restart when due.
            if self.procs[i].child.is_none() && !self.procs[i].gave_up {
                if self.procs[i].retry_at.map_or(false, |t| now >= t) {
                    let ns = self.ns.clone();
                    let p = &mut self.procs[i];
                    let mut cmd = command_for(&p.spec, ns.as_deref());
                    cmd.stdin(Stdio::null());
                    match cmd.spawn() {
                        Ok(c) => {
                            let msg = format!("started {} (pid {}) at priority {}{:?}", p.spec.name, c.id(), p.spec.priority, p.spec.policy);
                            p.child = Some(c);
                            p.started = Some(now);
                            // Ping from the start; a new process is "Starting" until its first reply.
                            p.next_heartbeat = now;
                            p.last_rtt = None;
                            p.retry_at = None;
                            self.note(msg);
                        }
                        Err(e) => {
                            let msg = format!("cannot start {}: {e}", p.spec.name);
                            self.fail(i, msg, now);
                        }
                    }
                }
                continue;
            }
            // Exit?
            let exited = match self.procs[i].child.as_mut().map(|c| c.try_wait()) {
                Some(Ok(Some(st))) => Some(format!("{} exited: {st}", self.procs[i].spec.name)),
                Some(Err(e)) => Some(format!("{}: wait failed: {e}", self.procs[i].spec.name)),
                _ => None,
            };
            if let Some(msg) = exited {
                self.procs[i].child = None;
                self.fail(i, msg, now);
                continue;
            }
            // Liveness.
            let due = self.procs[i].child.is_some() && now >= self.procs[i].next_heartbeat;
            if let (true, Some(service)) = (due, self.procs[i].spec.service.clone()) {
                let timeout = Duration::from_millis(self.procs[i].spec.timeout_ms);
                match ping(&service, self.ns.as_deref(), timeout) {
                    Ok(rtt) => {
                        let p = &mut self.procs[i];
                        p.last_rtt = Some(rtt);
                        p.next_heartbeat = now + Duration::from_millis(p.spec.heartbeat_ms);
                        // A process that has run cleanly for a whole window earns its backoff back.
                        if p.started.map_or(false, |s| now.duration_since(s) > Duration::from_secs(p.spec.window_s)) {
                            p.backoff = BACKOFF_FIRST;
                        }
                    }
                    Err(_) if self.procs[i].last_rtt.is_none()
                        && self.procs[i].started.is_some_and(|s| now.duration_since(s) < STARTUP_GRACE) =>
                    {
                        // Not attached yet: a new process has STARTUP_GRACE to attach its name.
                        let p = &mut self.procs[i];
                        p.next_heartbeat = now + Duration::from_millis(p.spec.heartbeat_ms);
                    }
                    Err(e) => {
                        let msg = format!("{} not responding ({e}); restarting", self.procs[i].spec.name);
                        if let Some(mut c) = self.procs[i].child.take() {
                            stop(&mut c);
                        }
                        self.fail(i, msg, now);
                    }
                }
            }
        }
    }

    fn fail(&mut self, i: usize, msg: String, now: Instant) {
        self.note(msg.clone());
        let p = &mut self.procs[i];
        p.last_failure = Some(msg);
        p.restarts.push_back(now);
        p.total_restarts += 1;
        let window = Duration::from_secs(p.spec.window_s);
        while p.restarts.front().map_or(false, |t| now.duration_since(*t) > window) {
            p.restarts.pop_front();
        }
        if !p.spec.critical && p.restarts.len() as u32 > p.spec.max_restarts {
            p.gave_up = true;
            let m = format!("{} gave up after {} restarts in {} s", p.spec.name, p.restarts.len(), p.spec.window_s);
            self.note(m);
            return;
        }
        let cap = if p.spec.critical { BACKOFF_CAP_CRITICAL } else { BACKOFF_CAP };
        p.retry_at = Some(now + p.backoff);
        p.backoff = (p.backoff * 2).min(cap);
    }

    pub fn status(&self) -> Vec<Status> {
        let now = Instant::now();
        self.procs
            .iter()
            .map(|p| Status {
                name: p.spec.name.clone(),
                state: if p.gave_up {
                    State::GaveUp
                } else if let Some(t) = p.retry_at {
                    State::Backoff { until_ms: t.saturating_duration_since(now).as_millis() as u64 }
                } else if p.last_rtt.is_some() || p.spec.service.is_none() {
                    State::Running
                } else {
                    State::Starting
                },
                pid: p.child.as_ref().map(|c| c.id()),
                restarts: p.total_restarts,
                last_failure: p.last_failure.clone(),
                last_rtt_us: p.last_rtt.map(|d| d.as_micros() as u64),
            })
            .collect()
    }

    pub fn uptime(&self) -> Duration {
        self.t0.elapsed()
    }

    /// Stop every child (supervisor shutdown).
    pub fn shutdown(&mut self) {
        for p in &mut self.procs {
            if let Some(mut c) = p.child.take() {
                stop(&mut c);
            }
            p.gave_up = true;
        }
    }

    /// Kill one child as a failure injection (tests and the HIL fault scenario).
    pub fn inject_kill(&mut self, name: &str) -> bool {
        for p in &mut self.procs {
            if p.spec.name == name {
                if let Some(c) = p.child.as_mut() {
                    let _ = c.kill();
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(name: &str) -> Spec {
        Spec {
            name: name.into(),
            path: "/data/vigil/bin/care-node".into(),
            args: vec![],
            service: Some("vigil-care".into()),
            priority: 45,
            policy: Policy::Fifo,
            cpus: vec![2],
            critical: true,
            heartbeat_ms: 500,
            timeout_ms: 1500,
            max_restarts: 10,
            window_s: 600,
            rationale: String::new(),
        }
    }

    #[test]
    fn the_shipped_rcu_plan_is_valid_and_orders_the_alarm_path_above_perception() {
        let plan: Plan = serde_json::from_str(include_str!("../plans/rcu.json")).unwrap();
        plan.validate().unwrap();
        let prio = |n: &str| plan.processes.iter().find(|p| p.name == n).unwrap().priority;
        assert!(prio("vigil-ecall") > prio("care-node"));
        // The modem bridge carries every acknowledgement: below the receiver it calls, above the care rules.
        assert!(prio("vigil-ecall") > prio("ecall-modem") && prio("ecall-modem") > prio("care-node"));
        assert!(prio("care-node") > prio("ceiling-node"));
        assert!(prio("ceiling-node") > prio("vigil-uplink"));
        // The site link carries the alarms to the gateway: below the care rules, above perception.
        assert!(prio("care-node") > prio("vigil-sitelink") && prio("vigil-sitelink") > prio("ceiling-node"));
        // The runtime and the camera feed perception: below the care rules and
        // the site link, above perception (45 > 44 > 30 > 25 > 20).
        assert!(prio("vigil-sitelink") > prio("room-node") && prio("room-node") > prio("camd"));
        assert!(prio("camd") > prio("ceiling-node"));
        // The radar process feeds the runtime too: below it, above the camera (30 > 26 > 25).
        assert!(prio("room-node") > prio("xm125d") && prio("xm125d") > prio("camd"));
        // A pendant's acknowledgement never waits behind a sensor feed (49 > 26).
        assert!(prio("ecall-modem") > prio("xm125d"));
        // Every binary the plan starts is one this workspace builds, and takes the
        // plan's arguments: tests/plan_args.rs, through each binary's own parser.
        // room-node refuses to start without its command gate's state file (a plan
        // without it would restart the room node forever).
        let args = |n: &str| plan.processes.iter().find(|p| p.name == n).unwrap().args.clone();
        assert!(args("room-node").windows(2).any(|w| w[0] == "--commands" && w[1].starts_with("/data/vigil/")));
        // The alarm path never shares a CPU with perception.
        let cpus = |n: &str| plan.processes.iter().find(|p| p.name == n).unwrap().cpus.clone();
        assert!(cpus("care-node").iter().all(|c| !cpus("ceiling-node").contains(c)));
        assert!(cpus("vigil-sitelink").iter().all(|c| !cpus("ceiling-node").contains(c)));
        assert!(cpus("ecall-modem").iter().all(|c| !cpus("ceiling-node").contains(c)));
    }

    #[test]
    fn qnx_startup_lines_use_the_documented_on_options() {
        assert_eq!(qnx_startup_line(&spec("care")), "on -d -p 45f -C 2 /data/vigil/bin/care-node");
    }

    #[test]
    fn plans_reject_duplicates_bad_priorities_and_short_timeouts() {
        let mut p = Plan { processes: vec![spec("a"), spec("a")] };
        assert!(p.validate().is_err());
        p.processes[1].name = "b".into();
        assert!(p.validate().is_ok());
        p.processes[1].priority = 255;
        assert!(p.validate().is_err());
        p.processes[1].priority = 10;
        p.processes[1].timeout_ms = 100;
        assert!(p.validate().is_err());
    }
}

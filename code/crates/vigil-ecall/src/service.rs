//! The `vigil-ecall` process on the Room Compute Unit.
//!
//! The receiver LaunchPad (CC1312R) is a radio modem on the RCU's UART: it
//! hands every received frame with its RSSI to this service and transmits
//! the acknowledgement this service returns, inside the pendant's 30 ms
//! listen window. On QNX the modem is behind a resource manager; in the
//! simulation the radio channel (link.rs) delivers the same bytes. Either
//! way the product logic is `Receiver`, unchanged.
//!
//! `EcallService` adds the radio's calibration around the receiver
//! (calibration.rs, ledger N-08): each pendant's carrier offset tracked from the
//! modem's DEMMAFC0 readings, with corrections in the acknowledgements; the
//! modem's own correction, disciplined against the RCU's clock from its packet
//! stamps and kept in `--radio`; and the dock's measurement with the wide filter.

use crate::calibration::{steps_hz, Discipline, DockCalibration, DockResult, OffsetTracker, RadioSetting, PAIRING_RX_BW_SETTING};
use crate::frame::{Frame, BODY_BYTES};
use crate::receiver::{ECallEvent, Pairing, Receiver};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use vigil_ipc::Server;

pub const SERVICE: &str = "vigil-ecall";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EcallReq {
    /// A frame from the radio modem: bytes after the sync word, RSSI, receive time.
    Frame { bytes: Vec<u8>, rssi_dbm: f32, t: f64 },
    /// Periodic supervision check.
    Tick { t: f64 },
    /// Pair a pendant (from onboarding: the key is written to the pendant over NFC/USB at the dock [D]).
    Pair(Pairing),
    /// A frame from the modem with the modem's own reading (protocol 2), for the radio's calibration.
    Heard(ModemFrame),
    /// The modem's radio: its resets, the RCU clock's reference, the dock.
    Radio(RadioReq),
}

/// A packet as the modem hands it over: the bytes after the sync word, its RSSI, the
/// RCU's time `t`, and the modem's reading: its millisecond clock at the packet's end
/// (it runs from the receiver's TCXO) and DEMMAFC0 (None if it could not read it).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModemFrame {
    pub bytes: Vec<u8>,
    pub rssi_dbm: f32,
    pub t: f64,
    pub rx_ms: u32,
    pub demmafc0: Option<i8>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RadioReq {
    /// The modem said Hello (it reset): the setting it must take now.
    ModemReset { t: f64 },
    /// The RCU's clock is (or is no longer) NTP-synchronised: the discipline runs only on a good reference.
    Reference { synchronised: bool, t: f64 },
    /// Pairing at the dock: measure `pendant`, now running on `applied_steps`, through the wide filter.
    DockStart { pendant: u32, applied_steps: i32, t: f64 },
    /// The dock's measurement is over: its result, and the modem back on its own filter.
    DockFinish { pendant: u32, t: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EcallRep {
    /// Transmit `ack` (if any) now; product events raised by this frame.
    Handled { ack: Option<Vec<u8>>, events: Vec<ECallEvent> },
    Events(Vec<ECallEvent>),
    Paired,
    /// Not accepted (bad CRC/MIC, unknown pendant, replay): nothing is transmitted.
    Rejected(String),
    /// A `Heard` frame handled: transmit `ack` now; then, if `radio` is set, give the
    /// modem that setting (the receiver retuned).
    Heard { ack: Option<Vec<u8>>, events: Vec<ECallEvent>, radio: Option<RadioSetting> },
    /// The setting the modem must take now.
    Radio(RadioSetting),
    /// The dock's result (None: too few frames, or another pendant), and the modem's setting.
    Docked { result: Option<DockResult>, radio: RadioSetting },
}

/// The receiver's counters on storage: each pendant's last accepted counter,
/// so a recorded frame is not accepted again after the RCU restarts.
///
/// A thread of its own writes the file (a temporary file, fsync, rename), so
/// storage never delays an acknowledgement, which the modem sends only within
/// 20 ms of the frame (modem::ACK_DEADLINE_MS). A crash between an accept and
/// the write loses at most the counters of that instant: a frame accepted just
/// before it could be accepted once more, raising its alarm again [D].
pub struct CounterStore {
    tx: mpsc::Sender<BTreeMap<u32, u32>>,
}

impl CounterStore {
    /// Read the counters kept at `path` (none yet: empty) and start the writer.
    /// A file that does not parse is an error: starting from zero would reopen
    /// the replay window it exists to close.
    pub fn open(path: &Path) -> io::Result<(CounterStore, BTreeMap<u32, u32>)> {
        let kept: BTreeMap<u32, u32> = match std::fs::read(path) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display())))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e),
        };
        let (tx, rx) = mpsc::channel::<BTreeMap<u32, u32>>();
        let path: PathBuf = path.to_path_buf();
        std::thread::Builder::new().name("ecall-counters".into()).spawn(move || {
            while let Ok(mut latest) = rx.recv() {
                // Only the newest snapshot matters: skip any that queued behind a slow write.
                while let Ok(next) = rx.try_recv() {
                    latest = next;
                }
                if let Err(e) = write_atomically(&path, &latest) {
                    eprintln!("ecall-node: cannot keep the counters in {}: {e}", path.display());
                }
            }
        })?;
        Ok((CounterStore { tx }, kept))
    }
}

fn write_atomically(path: &Path, counters: &BTreeMap<u32, u32>) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(&serde_json::to_vec(counters).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)?;
    if let Some(dir) = path.parent() {
        std::fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}

pub struct EcallNode {
    rx: Receiver,
    store: Option<CounterStore>,
    kept: BTreeMap<u32, u32>,
}

impl EcallNode {
    /// A receiver whose counters live in memory only (the simulation, tests).
    pub fn new(pairings: Vec<Pairing>, t0: f64) -> EcallNode {
        EcallNode { rx: Receiver::new(pairings, t0), store: None, kept: BTreeMap::new() }
    }

    /// The product's receiver: counters resumed from `kept` and kept on storage by `store`.
    pub fn with_store(pairings: Vec<Pairing>, t0: f64, store: CounterStore, kept: BTreeMap<u32, u32>) -> EcallNode {
        let mut rx = Receiver::new(pairings, t0);
        rx.restore(&kept);
        let kept = rx.counters();
        EcallNode { rx, store: Some(store), kept }
    }

    /// Hand the counters to the writer when an accept moved one.
    fn keep(&mut self) {
        let now = self.rx.counters();
        if now != self.kept {
            if let Some(s) = &self.store {
                let _ = s.tx.send(now.clone());
            }
            self.kept = now;
        }
    }

    pub fn handle(&mut self, req: EcallReq) -> EcallRep {
        match req {
            // The radio's calibration is EcallService's; the receiver alone takes a modem frame as a frame.
            EcallReq::Heard(h) => self.handle(EcallReq::Frame { bytes: h.bytes, rssi_dbm: h.rssi_dbm, t: h.t }),
            EcallReq::Radio(r) => EcallRep::Rejected(format!("{r:?}: the radio's calibration is EcallService's")),
            EcallReq::Frame { bytes, rssi_dbm, t } => match self.rx.on_frame(&bytes, rssi_dbm, t) {
                Ok(o) => {
                    self.keep();
                    EcallRep::Handled { ack: o.ack, events: o.events }
                }
                Err(e) => EcallRep::Rejected(format!("{e:?}")),
            },
            EcallReq::Tick { t } => EcallRep::Events(self.rx.tick(t)),
            EcallReq::Pair(p) => {
                // A new key starts that pendant's counters afresh (frames under the old key fail
                // the MIC); every other pendant keeps its counter, its last-heard time and the
                // hour's airtime already spent (Receiver::pair). The store then keeps the counters.
                self.rx.pair(p);
                self.keep();
                EcallRep::Paired
            }
        }
    }
}

/// Serve `node` (an `EcallNode`, or an `EcallService` with its radio's calibration)
/// under `SERVICE` until an IPC error.
pub fn serve(node: impl Into<EcallService>, ns: Option<&Path>) -> io::Result<()> {
    let mut svc = node.into();
    let mut server = match ns {
        Some(d) => Server::attach_in(d, SERVICE)?,
        None => Server::attach(SERVICE)?,
    };
    server.serve(|req: EcallReq| svc.handle(req), EcallRep::Rejected)
}

impl EcallNode {
    /// `Receiver::ack_with_correction`.
    pub fn ack_with_correction(&self, pendant: u32, counter: u32, correction: i16) -> Option<Vec<u8>> {
        self.rx.ack_with_correction(pendant, counter, correction)
    }

    /// `Receiver::last_counter`.
    pub fn last_counter(&self, pendant: u32) -> Option<u32> {
        self.rx.last_counter(pendant)
    }
}

/// What `--radio` keeps: the correction the receiver's modem runs on, fractFreq steps.
/// At install it holds the unit's factory record [D]; the discipline moves it after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioState {
    pub receiver_correction_steps: i32,
}

/// `RadioState` on storage, written by a thread of its own (temporary file, fsync,
/// rename) like the counters, so a retune never delays the acknowledgement it rides with.
/// Losing it would put the modem back on its factory word, up to its ageing since then
/// away from where every pendant now follows it.
pub struct RadioStore {
    tx: mpsc::Sender<RadioState>,
}

impl RadioStore {
    /// Read the state at `path` (None if there is none yet) and start the writer. A file
    /// that does not parse is an error, as for the counters.
    pub fn open(path: &Path) -> io::Result<(RadioStore, Option<RadioState>)> {
        let kept: Option<RadioState> = match std::fs::read(path) {
            Ok(b) => Some(serde_json::from_slice(&b).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display())))?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let (tx, rx) = mpsc::channel::<RadioState>();
        let path: PathBuf = path.to_path_buf();
        std::thread::Builder::new().name("ecall-radio".into()).spawn(move || {
            while let Ok(mut latest) = rx.recv() {
                while let Ok(next) = rx.try_recv() {
                    latest = next;
                }
                let r = (|| -> io::Result<()> {
                    let tmp = path.with_extension("tmp");
                    let mut f = std::fs::File::create(&tmp)?;
                    f.write_all(&serde_json::to_vec(&latest).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?)?;
                    f.sync_all()?;
                    std::fs::rename(&tmp, &path)?;
                    if let Some(dir) = path.parent() {
                        std::fs::File::open(dir)?.sync_all()?;
                    }
                    Ok(())
                })();
                if let Err(e) = r {
                    eprintln!("ecall-node: cannot keep the radio's correction in {}: {e}", path.display());
                }
            }
        })?;
        Ok((RadioStore { tx }, kept))
    }
}

/// The `vigil-ecall` service: the receiver (`EcallNode`) and its radio's calibration
/// (calibration.rs): each pendant's `OffsetTracker`, the modem's `Discipline`, and the
/// dock's `DockCalibration` while a pendant is being paired.
pub struct EcallService {
    node: EcallNode,
    trackers: BTreeMap<u32, OffsetTracker>,
    discipline: Discipline,
    dock: Option<DockCalibration>,
    store: Option<RadioStore>,
}

/// What an `EcallService` has become, for the simulator's checkpoint
/// (feature `sim-checkpoint`, never in a shipped build): the receiver, the
/// counters it keeps, and the radio calibration. A service with a file store
/// (the product's persistence) is refused: only the simulated one, which
/// keeps everything in memory, is checkpointed.
#[cfg(feature = "sim-checkpoint")]
#[derive(Clone, Serialize, Deserialize)]
pub struct EcallServiceState {
    rx: Receiver,
    kept: BTreeMap<u32, u32>,
    trackers: BTreeMap<u32, OffsetTracker>,
    discipline: Discipline,
    dock: Option<DockCalibration>,
}

#[cfg(feature = "sim-checkpoint")]
impl EcallService {
    pub fn export_state(&self) -> Result<EcallServiceState, String> {
        let EcallService { node, trackers, discipline, dock, store } = self;
        let EcallNode { rx, store: counters, kept } = node;
        if store.is_some() || counters.is_some() {
            return Err("E-Call service: a service with a file store is not checkpointed".into());
        }
        Ok(EcallServiceState { rx: rx.clone(), kept: kept.clone(), trackers: trackers.clone(), discipline: discipline.clone(), dock: dock.clone() })
    }

    /// Continue from `s` (`export_state` of a service built as this one was).
    pub fn import_state(&mut self, s: EcallServiceState) -> Result<(), String> {
        if self.store.is_some() || self.node.store.is_some() {
            return Err("E-Call service: a service with a file store is not checkpointed".into());
        }
        let EcallServiceState { rx, kept, trackers, discipline, dock } = s;
        self.node.rx = rx;
        self.node.kept = kept;
        self.trackers = trackers;
        self.discipline = discipline;
        self.dock = dock;
        Ok(())
    }
}

impl From<EcallNode> for EcallService {
    /// No radio calibration kept: the modem on its uncorrected word until disciplined.
    fn from(node: EcallNode) -> EcallService {
        EcallService::new(node, 0, None)
    }
}

impl EcallService {
    /// `node` with its modem running on `receiver_correction_steps` (from `--radio`),
    /// kept by `store` when it moves.
    pub fn new(node: EcallNode, receiver_correction_steps: i32, store: Option<RadioStore>) -> EcallService {
        EcallService { node, trackers: BTreeMap::new(), discipline: Discipline::new(receiver_correction_steps), dock: None, store }
    }

    pub fn node(&self) -> &EcallNode {
        &self.node
    }

    pub fn tracker(&self, pendant: u32) -> Option<&OffsetTracker> {
        self.trackers.get(&pendant)
    }

    pub fn discipline(&self) -> &Discipline {
        &self.discipline
    }

    /// What the modem must run on: the receiver's correction, and the wide filter while
    /// a pendant is measured at the dock.
    pub fn setting(&self) -> RadioSetting {
        let rx_bw = if self.dock.is_some() { PAIRING_RX_BW_SETTING } else { 0 };
        RadioSetting { rx_bw, ..self.discipline.setting() }
    }

    fn retune(&mut self, t: f64) -> Option<RadioSetting> {
        if self.dock.is_some() {
            return None;
        }
        let step = self.discipline.retune(t)?;
        // Every pendant now reads the receiver's move the other way; their trackers know it.
        for tr in self.trackers.values_mut() {
            tr.shift(steps_hz(step));
        }
        if let Some(s) = &self.store {
            let _ = s.tx.send(RadioState { receiver_correction_steps: self.discipline.applied_steps });
        }
        Some(self.setting())
    }

    pub fn handle(&mut self, req: EcallReq) -> EcallRep {
        match req {
            EcallReq::Heard(h) => {
                self.discipline.observe(h.rx_ms, h.t);
                let id = Frame::peek_pendant(&h.bytes);
                let counter = (h.bytes.len() == BODY_BYTES).then(|| u32::from_be_bytes(h.bytes[5..9].try_into().unwrap()));
                let before = id.and_then(|p| self.node.last_counter(p));
                let rep = self.node.handle(EcallReq::Frame { bytes: h.bytes, rssi_dbm: h.rssi_dbm, t: h.t });
                let EcallRep::Handled { mut ack, events } = rep else { return rep };
                // Accepted, so the id and counter are the authenticated frame's.
                let (Some(id), Some(counter)) = (id, counter) else { return EcallRep::Heard { ack, events, radio: None } };
                let fresh = before.is_none_or(|b| counter > b);
                match self.dock.as_mut() {
                    Some(d) if d.pendant == id => {
                        if let (true, Some(r)) = (fresh, h.demmafc0) {
                            d.observe(r);
                        }
                    }
                    _ if ack.is_some() => {
                        let step = self.trackers.entry(id).or_default().observe(counter, fresh, h.demmafc0, h.t);
                        if step != 0 {
                            ack = self.node.ack_with_correction(id, counter, step);
                        }
                    }
                    _ => {}
                }
                let radio = self.retune(h.t);
                EcallRep::Heard { ack, events, radio }
            }
            EcallReq::Radio(RadioReq::ModemReset { .. }) => {
                self.discipline.modem_reset();
                EcallRep::Radio(self.setting())
            }
            EcallReq::Radio(RadioReq::Reference { synchronised, .. }) => {
                self.discipline.set_reference(synchronised);
                EcallRep::Radio(self.setting())
            }
            EcallReq::Radio(RadioReq::DockStart { pendant, applied_steps, .. }) => {
                self.dock = Some(DockCalibration::new(pendant, applied_steps));
                EcallRep::Radio(self.setting())
            }
            EcallReq::Radio(RadioReq::DockFinish { pendant, .. }) => {
                let result = self.dock.take().filter(|d| d.pendant == pendant).and_then(|d| d.result());
                if result.is_some() {
                    // The dock writes the new correction into the pendant: its tracking starts afresh.
                    self.trackers.remove(&pendant);
                }
                EcallRep::Docked { result, radio: self.setting() }
            }
            EcallReq::Pair(p) => {
                self.trackers.remove(&p.pendant);
                self.node.handle(EcallReq::Pair(p))
            }
            other => self.node.handle(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{Frame, Kind};
    use crate::pendant::SUPERVISION_S;
    use crate::radio::DUTY_WINDOW_S;
    use vigil_ipc::Client;

    /// How long `connect` waits for `serve` to attach its name. A `serve` that cannot attach
    /// ends its thread, and that ends the wait at once with its own error: this bounds only a
    /// thread that lives while its name never answers. The tests run at nice 19 in the idle
    /// scheduling class beside other work; this is 6 times the 10 s vigil-nodes'
    /// tests/ecall_modem.rs gives this same service.
    const ATTACH_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

    /// A client of `SERVICE` in `dir` once `server`, the thread running `serve`, has attached it.
    /// Err: `serve`'s own error (its kind, "serve in <dir>: ...") once its thread has ended, or
    /// TimedOut with the last connect error after `ATTACH_WAIT`. A panic in `serve` is raised here.
    fn connect(dir: &Path, server: std::thread::JoinHandle<io::Result<()>>) -> io::Result<Client> {
        let t0 = std::time::Instant::now();
        loop {
            let last = match Client::open_in(dir, SERVICE) {
                Ok(c) => return Ok(c),
                Err(e) => e,
            };
            if server.is_finished() {
                let e = match server.join() {
                    Ok(r) => r.err().unwrap_or_else(|| io::Error::other("returned")),
                    Err(panic) => std::panic::resume_unwind(panic),
                };
                return Err(io::Error::new(e.kind(), format!("serve in {}: {e}", dir.display())));
            }
            if t0.elapsed() > ATTACH_WAIT {
                return Err(io::Error::new(io::ErrorKind::TimedOut, format!("{SERVICE} not attached in {} after {ATTACH_WAIT:?}: {last}", dir.display())));
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn the_service_answers_over_ipc_with_an_ack_and_one_alarm() {
        let dir = std::env::temp_dir().join(format!("vigil-ecall-ns-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = Pairing { pendant: 9, key: *b"pendant-key-0009", resident: "resident-9".into(), low_battery_volts: 2.6 };
        let node = EcallNode::new(vec![p.clone()], 0.0);
        let d2 = dir.clone();
        let mut c = connect(&dir, std::thread::spawn(move || serve(node, Some(&d2)))).unwrap();
        let f = Frame { pendant: 9, counter: 1, kind: Kind::Alarm, battery: 190 };
        let rep: EcallRep = c.call(&EcallReq::Frame { bytes: f.encode(&p.key), rssi_dbm: -99.0, t: 1.0 }).unwrap();
        let EcallRep::Handled { ack, events } = rep else { panic!("{rep:?}") };
        assert!(ack.is_some());
        assert!(matches!(events[..], [ECallEvent::Pressed { pendant: 9, .. }]));
        let rep: EcallRep = c.call(&EcallReq::Frame { bytes: vec![0; 3], rssi_dbm: -99.0, t: 1.0 }).unwrap();
        assert!(matches!(rep, EcallRep::Rejected(_)));
    }

    /// `connect` against a `serve` that cannot attach: a namespace dir whose socket path is
    /// longer than sun_path (108 bytes with its NUL), as under a deep TMPDIR. The wait ends with
    /// serve's bind error before the deadline, not at it (the test above once retried for 16 h).
    #[cfg(target_os = "linux")]
    #[test]
    fn a_service_that_cannot_attach_fails_the_wait_with_its_own_error() {
        let dir = std::env::temp_dir().join(format!("vigil-ecall-deep-{}", std::process::id())).join("d".repeat(108));
        let d2 = dir.clone();
        let t0 = std::time::Instant::now();
        let Err(e) = connect(&dir, std::thread::spawn(move || serve(EcallNode::new(Vec::new(), 0.0), Some(&d2)))) else {
            panic!("connected through a socket path longer than sun_path")
        };
        assert!(t0.elapsed() < ATTACH_WAIT, "the wait ran to its deadline: {e}");
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput, "not the bind error: {e}");
        assert!(e.to_string().starts_with("serve in "), "not serve's own error: {e}");
    }

    #[test]
    fn a_recorded_frame_is_refused_after_a_restart() {
        let dir = std::env::temp_dir().join(format!("vigil-ecall-counters-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("counters.json");
        let _ = std::fs::remove_file(&path);
        let p = Pairing { pendant: 9, key: *b"pendant-key-0009", resident: "resident-9".into(), low_battery_volts: 2.6 };
        let q = Pairing { pendant: 10, key: *b"pendant-key-0010", resident: "resident-10".into(), low_battery_volts: 2.6 };
        let alarm = Frame { pendant: 9, counter: 41, kind: Kind::Alarm, battery: 190 }.encode(&p.key);
        let other = Frame { pendant: 10, counter: 7, kind: Kind::Supervision, battery: 190 }.encode(&q.key);
        {
            let (store, kept) = CounterStore::open(&path).unwrap();
            assert!(kept.is_empty(), "a new RCU has no counters yet");
            let mut node = EcallNode::with_store(vec![p.clone(), q.clone()], 0.0, store, kept);
            assert!(matches!(node.handle(EcallReq::Frame { bytes: alarm.clone(), rssi_dbm: -80.0, t: 1.0 }), EcallRep::Handled { .. }));
            assert!(matches!(node.handle(EcallReq::Frame { bytes: other.clone(), rssi_dbm: -80.0, t: 2.0 }), EcallRep::Handled { .. }));
        }
        // The writer is its own thread: wait for the file, then "restart".
        let want: BTreeMap<u32, u32> = [(9, 41), (10, 7)].into_iter().collect();
        wait_for_counters(&path, &want);
        let (store, kept) = CounterStore::open(&path).unwrap();
        assert_eq!(kept, want);
        let mut node = EcallNode::with_store(vec![p.clone(), q.clone()], 0.0, store, kept);
        // The recorded alarm has the last accepted counter: a retry to the receiver, acknowledged
        // again, but no second alarm. Without the kept counters it would raise one.
        let EcallRep::Handled { events, .. } = node.handle(EcallReq::Frame { bytes: alarm.clone(), rssi_dbm: -80.0, t: 3.0 }) else {
            panic!("a retry is acknowledged")
        };
        assert!(events.is_empty(), "the recorded alarm raises nothing after the restart");
        let mut forgetful = EcallNode::new(vec![p.clone(), q.clone()], 0.0);
        let EcallRep::Handled { events, .. } = forgetful.handle(EcallReq::Frame { bytes: alarm, rssi_dbm: -80.0, t: 3.0 }) else { panic!() };
        assert_eq!(events.len(), 1, "without kept counters the replay is an alarm");
        let older = Frame { pendant: 9, counter: 40, kind: Kind::Alarm, battery: 190 }.encode(&p.key);
        assert!(matches!(node.handle(EcallReq::Frame { bytes: older, rssi_dbm: -80.0, t: 3.0 }), EcallRep::Rejected(_)));
        let next = Frame { pendant: 9, counter: 42, kind: Kind::Alarm, battery: 190 }.encode(&p.key);
        assert!(matches!(node.handle(EcallReq::Frame { bytes: next, rssi_dbm: -80.0, t: 3.0 }), EcallRep::Handled { .. }), "the next press is a new alarm");
        // Re-pairing pendant 9 starts its counters afresh; pendant 10 keeps its own.
        let p2 = Pairing { key: *b"pendant-key-9new", ..p };
        node.handle(EcallReq::Pair(p2.clone()));
        let fresh = Frame { pendant: 9, counter: 1, kind: Kind::Alarm, battery: 190 }.encode(&p2.key);
        assert!(matches!(node.handle(EcallReq::Frame { bytes: fresh, rssi_dbm: -80.0, t: 4.0 }), EcallRep::Handled { .. }));
        let older10 = Frame { pendant: 10, counter: 6, kind: Kind::Supervision, battery: 190 }.encode(&q.key);
        assert!(matches!(node.handle(EcallReq::Frame { bytes: older10, rssi_dbm: -80.0, t: 4.0 }), EcallRep::Rejected(_)), "pendant 10 kept its counter");
        // Storage keeps the same: pendant 9 from its new start, pendant 10 where it was.
        wait_for_counters(&path, &[(9, 1), (10, 7)].into_iter().collect());
        // A damaged counters file is an error, not a fresh start.
        std::fs::write(&path, b"{not json").unwrap();
        assert!(CounterStore::open(&path).is_err());
    }

    /// The writer is its own thread: wait until the file at `path` holds `want`.
    fn wait_for_counters(path: &Path, want: &BTreeMap<u32, u32>) {
        let t0 = std::time::Instant::now();
        loop {
            let kept: Option<BTreeMap<u32, u32>> = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok());
            if kept.as_ref() == Some(want) {
                return;
            }
            assert!(t0.elapsed() < std::time::Duration::from_secs(5), "the counters never reached storage: {kept:?}, want {want:?}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// Hand `node` one frame from `who`; whether it was acknowledged.
    fn acked(node: &mut EcallNode, who: &Pairing, counter: u32, kind: Kind, t: f64) -> bool {
        let bytes = Frame { pendant: who.pendant, counter, kind, battery: 190 }.encode(&who.key);
        match node.handle(EcallReq::Frame { bytes, rssi_dbm: -80.0, t }) {
            EcallRep::Handled { ack, .. } => ack.is_some(),
            rep => panic!("{rep:?}"),
        }
    }

    #[test]
    fn re_pairing_one_pendant_keeps_the_others_heard_and_the_hours_airtime() {
        let p = Pairing { pendant: 9, key: *b"pendant-key-0009", resident: "resident-9".into(), low_battery_volts: 2.6 };
        let q = Pairing { pendant: 10, key: *b"pendant-key-0010", resident: "resident-10".into(), low_battery_volts: 2.6 };
        let mut node = EcallNode::new(vec![p.clone(), q.clone()], 0.0);
        // Both check in every supervision period from t = 100 s.
        for i in 0..5u32 {
            let t = 100.0 + f64::from(i) * SUPERVISION_S;
            assert!(acked(&mut node, &p, i + 1, Kind::Supervision, t));
            assert!(acked(&mut node, &q, i + 1, Kind::Supervision, t));
        }
        // Pendant 10's alarms then spend the hour's airtime until an acknowledgement is refused.
        let (mut counter, mut t) = (5, 2600.0);
        loop {
            counter += 1;
            t += 0.5;
            if !acked(&mut node, &q, counter, Kind::Alarm, t) {
                break;
            }
            assert!(t < 3000.0, "the duty cycle never ran out");
        }
        assert_eq!(node.handle(EcallReq::Tick { t: 3000.0 }), EcallRep::Events(vec![]));
        // Re-pair pendant 9 at t = 3000 s, the RCU running for 50 min.
        assert_eq!(node.handle(EcallReq::Pair(Pairing { key: *b"pendant-key-9new", ..p.clone() })), EcallRep::Paired);
        assert_eq!(node.handle(EcallReq::Tick { t: 3100.0 }), EcallRep::Events(vec![]), "neither pendant reads not heard");
        // The airtime spent before the re-pairing still counts: the next alarm's ack is refused ...
        assert!(!acked(&mut node, &q, counter + 1, Kind::Alarm, 3100.0), "the re-pairing gave back the hour's airtime");
        // ... until the hour has passed.
        assert!(acked(&mut node, &q, counter + 2, Kind::Alarm, t + DUTY_WINDOW_S + 1.0));
    }
}

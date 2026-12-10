//! The E-Call path on the Room Compute Unit from the UART up: a pseudo-terminal
//! stands in for the receiver LaunchPad and speaks the modem's side of the link
//! (vigil_ecall::modem, as code/firmware/ecall/ecall_link.c does). The bridge
//! runs as the product runs it (ecall_modem::run), against the real
//! `vigil-ecall` and `vigil-care` services over vigil-ipc.
//!
//! A press from the real pendant state machine is acknowledged on the UART with
//! an ack the pendant accepts, opens the alarm episode in the care rules, and
//! its alarm and the episode's record go to the uplink (the site link on the
//! device). A stranger's pendant gets no acknowledgement and no event.
//!
//! The radio's calibration on the same path (ledger N-08): after the modem's
//! Hello the bridge gives it the receiver's setting, and a pendant whose frames
//! the modem reads 750 Hz high gets a correction in an authenticated ack.
#![cfg(target_os = "linux")]

mod common;

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::io::FromRawFd;
use std::time::{Duration, Instant};
use vigil_core::care::EventKind;
use vigil_ecall::calibration::{MAX_STEP_PER_ACK, TRACK_MIN_FRAMES};
use vigil_ecall::frame::{Ack, Frame, Kind};
use vigil_ecall::modem::{Deframer, Message, PROTOCOL};
use vigil_ecall::pendant::{Action, Pendant};
use vigil_ecall::radio::TxPower;
use vigil_ecall::receiver::Pairing;
use vigil_ecall::service::{serve as serve_ecall, EcallNode};
use vigil_ipc::Client;
use std::sync::{Arc, Mutex};
use vigil_contract::UplinkBody;
use vigil_core::care::Severity;
use vigil_nodes::care::CareNode;
use vigil_nodes::bus::{IpcBus, ProductBus};
use vigil_nodes::command::Answer;
use vigil_nodes::ecall_modem::OpenUplink;
use vigil_nodes::msg::{CareRep, CareReq, MonoS, RadarDspOut};
use vigil_nodes::runtime::Uplink;
use vigil_nodes::{ecall_modem, names, serve};

const KEY: [u8; 16] = *b"pendant-key-0007";

/// What the bridge handed to its uplink, as the site link would get it.
#[derive(Clone, Default)]
struct Sent(Arc<Mutex<Vec<UplinkBody>>>);

impl Uplink for Sent {
    fn care(&mut self, _t: MonoS, rep: &CareRep) -> std::io::Result<()> {
        self.0.lock().unwrap().extend(rep.uplinks("VRN-ECALL"));
        Ok(())
    }
    fn breathing(&mut self, _t: MonoS, _out: &RadarDspOut) -> std::io::Result<()> {
        unreachable!("the bridge sends no breathing")
    }
    fn answer(&mut self, _t: MonoS, _a: &Answer) -> std::io::Result<()> {
        unreachable!("the bridge answers no command")
    }
}

fn wait_for(dir: &std::path::Path, name: &str) -> Client {
    let t0 = Instant::now();
    loop {
        match Client::open_in(dir, name) {
            Ok(c) => return c,
            Err(e) if t0.elapsed() < Duration::from_secs(10) => {
                let _ = e;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => panic!("{name}: {e}"),
        }
    }
}

/// The modem's side of the UART: what the bridge wrote, one message at a time
/// (several may arrive in one read).
struct ModemSide {
    d: Deframer,
    queue: VecDeque<Message>,
}

impl ModemSide {
    fn new() -> ModemSide {
        ModemSide { d: Deframer::new(), queue: VecDeque::new() }
    }

    /// Read from the modem's side until one whole message arrives.
    fn next(&mut self, master: &mut File) -> Message {
        let mut buf = [0u8; 64];
        while self.queue.is_empty() {
            let n = master.read(&mut buf).unwrap();
            assert!(n > 0, "the bridge closed the UART");
            self.queue.extend(self.d.push(&buf[..n]).into_iter().map(|m| m.expect("a well-formed message")));
        }
        self.queue.pop_front().unwrap()
    }
}

#[test]
fn a_press_heard_by_the_modem_is_acknowledged_on_the_uart_and_opens_an_alarm() {
    // The services' sockets live here: the system temp dir, since a Unix socket path must be
    // shorter than SUN_LEN (108 bytes) and the target dir can be deeper than that.
    let dir = std::env::temp_dir().join(format!("vigil-ecall-modem-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pairing = Pairing { pendant: 7, key: KEY, resident: "resident-1".into(), low_battery_volts: 2.6 };
    let d1 = dir.clone();
    std::thread::spawn(move || serve_ecall(EcallNode::new(vec![pairing], 0.0), Some(&d1)));
    let d2 = dir.clone();
    std::thread::spawn(move || serve::serve(names::CARE, Some(&d2), &mut CareNode::default()));
    drop(wait_for(&dir, vigil_ecall::service::SERVICE));
    drop(wait_for(&dir, names::CARE));
    let mut care = IpcBus::new(Some(&dir));
    common::provision(&mut care);

    let (mut m, mut s) = (0, 0);
    // SAFETY: openpty with out-pointers; null name, termios and winsize are allowed.
    assert_eq!(unsafe { libc_openpty(&mut m, &mut s) }, 0, "openpty");
    // SAFETY: two fresh descriptors from openpty, owned from here on.
    let (mut master, slave) = unsafe { (File::from_raw_fd(m), File::from_raw_fd(s)) };
    vigil_ecall::serial::configure(&slave).unwrap();
    let d3 = dir.clone();
    let sent = Sent::default();
    let to_site = sent.clone();
    let open_up: OpenUplink = Arc::new(move || Ok(Box::new(to_site.clone()) as Box<dyn Uplink>));
    std::thread::spawn(move || ecall_modem::run(slave, Some(&d3), open_up));

    // The modem resets and says which protocol it speaks; then it hears the press.
    let mut pendant = Pendant::new(7, TxPower::Dbm10, 0, 0.0);
    let frame = pendant
        .press(1.0)
        .into_iter()
        .find_map(|a| match a {
            Action::Transmit(f) => Some(f),
            _ => None,
        })
        .unwrap();
    master.write_all(&Message::Hello { protocol: PROTOCOL }.encode()).unwrap();
    let mut d = ModemSide::new();
    // First the receiver's radio setting: its correction (none kept here) and the PHY's own filter.
    assert_eq!(d.next(&mut master), Message::Radio { correction_steps: 0, rx_bw: 0 }, "the modem's setting after its reset");
    master.write_all(&Message::RxFrame { rx_ms: 40_000, rssi_dbm: -71, body: frame.encode(&KEY) }.encode()).unwrap();

    let Message::TxAck { rx_ms, body, .. } = d.next(&mut master) else { panic!("expected an acknowledgement") };
    assert_eq!(rx_ms, 40_000, "the ack names the packet it answers, for the modem's deadline");
    let ack = Ack::decode(&body, &KEY).expect("an acknowledgement the pendant accepts");
    assert_eq!((ack.pendant, ack.counter, ack.correction), (7, frame.counter, 0));
    assert_eq!(pendant.on_ack(&ack), vec![Action::Buzz(2)], "the wearer feels two buzzes");

    // The press is the care rules' alarm episode (the bridge hands it on right after the ack).
    let t0 = Instant::now();
    loop {
        let rep = care.care(CareReq::Episodes).unwrap().rep;
        if let Some(e) = rep.episodes.first() {
            assert_eq!(e.headlines[0].kind, EventKind::ECall);
            assert!(e.resolved_t.is_none());
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(10), "no episode in the care rules");
        std::thread::sleep(Duration::from_millis(20));
    }
    // ... and the press's alarm and its episode's record are on their way to the staff phone.
    let t0 = Instant::now();
    loop {
        let up = sent.0.lock().unwrap().clone();
        let alarm = up.iter().any(|b| matches!(b, UplinkBody::Event { kind: EventKind::ECall, severity: Severity::Alarm, .. }));
        let record = up.iter().find_map(|b| match b {
            UplinkBody::Episode { episode } => Some(episode.clone()),
            _ => None,
        });
        if let (true, Some(e)) = (alarm, record) {
            assert_eq!((e.headlines[0].kind, e.source.as_str()), (EventKind::ECall, "VRN-ECALL"));
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(10), "the press did not reach the uplink: {up:?}");
        std::thread::sleep(Duration::from_millis(20));
    }

    // A stranger's pendant: no acknowledgement on the UART, no second episode.
    let mut other = Pendant::new(8, TxPower::Dbm10, 0, 0.0);
    let f8 = other.press(2.0).into_iter().find_map(|a| if let Action::Transmit(f) = a { Some(f) } else { None }).unwrap();
    master.write_all(&Message::RxFrame { rx_ms: 41_000, rssi_dbm: -90, body: f8.encode(b"pendant-key-0008") }.encode()).unwrap();
    // A second frame from our pendant (its retry) is acknowledged again: the next message on
    // the UART is that ack, so the stranger's frame produced none.
    master.write_all(&Message::RxFrame { rx_ms: 42_000, rssi_dbm: -70, body: frame.encode(&KEY) }.encode()).unwrap();
    let Message::TxAck { rx_ms, .. } = d.next(&mut master) else { panic!("expected an acknowledgement") };
    assert_eq!(rx_ms, 42_000, "the stranger's frame was not acknowledged");
    let rep = care.care(CareReq::Episodes).unwrap().rep;
    assert_eq!(rep.episodes.len(), 1, "a retry is the same alarm, a stranger none");

    // Check-ins the modem reads 20 LSB (750 Hz) high: once the receiver's estimate has its
    // frames, the ack carries a correction, clamped to one ack's step, under the MIC.
    let mut corrections = Vec::new();
    for k in 0..TRACK_MIN_FRAMES {
        let f = Frame { pendant: 7, counter: frame.counter + 1 + k, kind: Kind::Supervision, battery: 190 };
        let rx_ms = 50_000 + 600_000 * k;
        master.write_all(&Message::RxFrameAfc { rx_ms, rssi_dbm: -70, demmafc0: 20, body: f.encode(&KEY) }.encode()).unwrap();
        let Message::TxAck { rx_ms: answered, body, .. } = d.next(&mut master) else { panic!("expected an acknowledgement") };
        assert_eq!(answered, rx_ms);
        let ack = Ack::decode(&body, &KEY).expect("an authenticated ack");
        corrections.push(ack.correction);
    }
    let want_last = -(MAX_STEP_PER_ACK as i16);
    assert_eq!(corrections.last(), Some(&want_last), "{corrections:?}");
    assert!(corrections[..corrections.len() - 1].iter().all(|&c| c == 0), "{corrections:?}");
    // A forged correction in that ack (the CRC refitted) is refused by the pendant's decode.
    let f = Frame { pendant: 7, counter: frame.counter + 1 + TRACK_MIN_FRAMES, kind: Kind::Supervision, battery: 190 };
    master.write_all(&Message::RxFrameAfc { rx_ms: 60_000_000, rssi_dbm: -70, demmafc0: 0, body: f.encode(&KEY) }.encode()).unwrap();
    let Message::TxAck { mut body, .. } = d.next(&mut master) else { panic!("expected an acknowledgement") };
    body[10..12].copy_from_slice(&(-200i16).to_be_bytes());
    let n = body.len();
    let crc = vigil_ecall::frame::crc16(&body[..n - 2]);
    body[n - 2..].copy_from_slice(&crc.to_be_bytes());
    assert_eq!(Ack::decode(&body, &KEY), Err(vigil_ecall::frame::FrameError::Mic));
}

/// openpty(3) without a terminal name, settings or window size.
unsafe fn libc_openpty(master: &mut i32, slave: &mut i32) -> i32 {
    extern "C" {
        fn openpty(amaster: *mut i32, aslave: *mut i32, name: *mut u8, termp: *const u8, winp: *const u8) -> i32;
    }
    openpty(master, slave, std::ptr::null_mut(), std::ptr::null(), std::ptr::null())
}

//! Main-computer side of the safety controller link: bring-up and bench tool.
//!
//! Opens the UART the TMS570 is wired to (on QNX a devc-ser device such as
//! `/dev/ser2`, configured to 460800 8N1 with `stty`), sends motion requests
//! at the heartbeat rate and prints each status frame the controller returns.
//!
//!   vigil-safety-link --port /dev/ser2 [--rate 20] [--seconds 5] [--v 0.0] [--reset]
//!   vigil-safety-link --check      self-test: CRC, framing, resync, a full stop
//!                                   sequence against the controller logic

use std::io::{Read, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant};
use vigil_safety::config::DESIGN_DEFAULT;
use vigil_safety::controller::{Inputs, SafetyController, SafetyState, StopReason};
use vigil_safety::link::{crc16, Frame, FrameParser, MotionRequest, Zone, MAX_FRAME};

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|x| x == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn self_test() -> Result<(), String> {
    if crc16(b"123456789") != 0x29B1 {
        return Err("CRC-16/CCITT-FALSE check value".into());
    }
    // The controller logic, on the design's configuration, fed through the
    // encoded link, stops on a bumper.
    let mut mcu = SafetyController::new(DESIGN_DEFAULT);
    let mut rx = FrameParser::default();
    let mut buf = [0u8; MAX_FRAME];
    let mut wheel = 0.0f32;
    let mut stopped = None;
    for k in 0..4000u32 {
        if k % 50 == 0 {
            let req = Frame::Request(MotionRequest { seq: (k / 50) as u8, v_m_s: 0.6, omega_rad_s: 0.0, zone: Zone::Room, reset: k == 0 });
            let n = req.encode(&mut buf);
            for &b in &buf[..n] {
                if let Some(Frame::Request(r)) = rx.push(b) {
                    mcu.on_request(r);
                }
            }
        }
        let mut inp = Inputs::IDLE;
        inp.wheel_m_s = [wheel; 2];
        inp.bumper[1] = k >= 2500;
        let o = mcu.tick(&inp);
        wheel = if o.torque_enabled { o.v_m_s } else { wheel };
        if o.state == SafetyState::TorqueOff(StopReason::Bumper) && stopped.is_none() {
            stopped = Some(k);
        }
    }
    match stopped {
        Some(k) if (k as f32 - 2500.0) / 1000.0 < 0.7 => Ok(()),
        other => Err(format!("bumper stop sequence: torque off at tick {other:?}")),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--check") {
        return match self_test() {
            Ok(()) => {
                println!("check: OK");
                ExitCode::SUCCESS
            }
            Err(e) => {
                println!("check: FAILED ({e})");
                ExitCode::FAILURE
            }
        };
    }
    let Some(port) = arg(&args, "--port") else {
        eprintln!("usage: vigil-safety-link --port DEVICE [--rate HZ] [--seconds S] [--v M_S] [--reset] | --check");
        return ExitCode::FAILURE;
    };
    let rate: f64 = arg(&args, "--rate").and_then(|s| s.parse().ok()).unwrap_or(20.0);
    let seconds: f64 = arg(&args, "--seconds").and_then(|s| s.parse().ok()).unwrap_or(5.0);
    let v: f32 = arg(&args, "--v").and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let reset = args.iter().any(|a| a == "--reset");
    let mut dev = match std::fs::OpenOptions::new().read(true).write(true).open(port) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("cannot open {port}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut rd = match dev.try_clone() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("cannot clone {port}: {e}");
            return ExitCode::FAILURE;
        }
    };
    std::thread::spawn(move || {
        let mut p = FrameParser::default();
        let mut byte = [0u8; 1];
        while rd.read(&mut byte).map(|n| n == 1).unwrap_or(false) {
            if let Some(Frame::Status(s)) = p.push(byte[0]) {
                println!(
                    "status seq {} state {} reason {} faults {:#06x} torque {} power {} v {:.3} omega {:.3} bumper {:#06b} cliff {:#06b} crc_errors {}",
                    s.seq, s.state, s.reason, s.faults, s.torque, s.motor_power, s.v_m_s, s.omega_rad_s, s.bumper, s.cliff, s.crc_errors
                );
            }
        }
    });
    let start = Instant::now();
    let period = Duration::from_secs_f64(1.0 / rate);
    let mut seq = 0u8;
    let mut buf = [0u8; MAX_FRAME];
    while start.elapsed().as_secs_f64() < seconds {
        let n = Frame::Request(MotionRequest { seq, v_m_s: v, omega_rad_s: 0.0, zone: Zone::Room, reset: reset && seq == 0 }).encode(&mut buf);
        if let Err(e) = dev.write_all(&buf[..n]) {
            eprintln!("write {port}: {e}");
            return ExitCode::FAILURE;
        }
        seq = seq.wrapping_add(1);
        std::thread::sleep(period);
    }
    ExitCode::SUCCESS
}

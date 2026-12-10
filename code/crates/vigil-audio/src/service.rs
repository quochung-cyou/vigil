//! The `vigil-audio` process (room node, and the same on the robot): call
//! control with the consent rules of session.rs, and the relay of 20 ms
//! G.711 frames. A frame is accepted only while a call is open, so the
//! microphone path cannot stream outside a call.

use crate::session::{CallRequest, CarePlanConsent, MicIndicator, Session};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;
use vigil_ipc::Server;

pub const SERVICE: &str = "vigil-audio";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AudioReq {
    Call { req: CallRequest, alarm_open: bool },
    Accept { t: f64 },
    HangUp { t: f64, by: String },
    Tick { t: f64 },
    /// A 20 ms G.711 µ-law frame (160 bytes) towards the room speaker.
    Frame { seq: u32, payload: Vec<u8> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AudioRep {
    Mic(MicIndicator),
    Played { seq: u32 },
    Refused(String),
}

pub struct AudioNode {
    pub session: Session,
    last_seq: Option<u32>,
}

impl AudioNode {
    pub fn new(consent: CarePlanConsent) -> AudioNode {
        AudioNode { session: Session::new(consent), last_seq: None }
    }

    pub fn handle(&mut self, req: AudioReq) -> AudioRep {
        match req {
            AudioReq::Call { req, alarm_open } => match self.session.request(req, alarm_open) {
                Ok(m) => AudioRep::Mic(m),
                Err(e) => AudioRep::Refused(e),
            },
            AudioReq::Accept { t } => match self.session.accept(t) {
                Ok(m) => AudioRep::Mic(m),
                Err(e) => AudioRep::Refused(e),
            },
            AudioReq::HangUp { t, by } => {
                self.session.hang_up(t, &by);
                self.last_seq = None;
                AudioRep::Mic(self.session.mic())
            }
            AudioReq::Tick { t } => {
                self.session.tick(t);
                AudioRep::Mic(self.session.mic())
            }
            AudioReq::Frame { seq, payload } => {
                if !self.session.may_stream() {
                    return AudioRep::Refused("no open call".into());
                }
                if payload.len() != crate::g711::FRAME_SAMPLES {
                    return AudioRep::Refused(format!("frame of {} bytes, expected 160", payload.len()));
                }
                if self.last_seq.is_some_and(|s| seq <= s) {
                    return AudioRep::Refused("late or repeated frame".into());
                }
                self.last_seq = Some(seq);
                AudioRep::Played { seq }
            }
        }
    }
}

pub fn serve(mut node: AudioNode, ns: Option<&Path>) -> io::Result<()> {
    let mut server = match ns {
        Some(d) => Server::attach_in(d, SERVICE)?,
        None => Server::attach(SERVICE)?,
    };
    server.serve(|req: AudioReq| node.handle(req), AudioRep::Refused)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Purpose;

    #[test]
    fn frames_flow_only_inside_an_open_call() {
        let mut n = AudioNode::new(CarePlanConsent::default());
        let frame = vec![0xFFu8; 160];
        assert!(matches!(n.handle(AudioReq::Frame { seq: 1, payload: frame.clone() }), AudioRep::Refused(_)));
        let req = CallRequest { caller: "staff-2".into(), purpose: Purpose::Emergency, t: 0.0, local_time_s: 7900.0 };
        assert_eq!(n.handle(AudioReq::Call { req, alarm_open: true }), AudioRep::Mic(MicIndicator::Live));
        assert_eq!(n.handle(AudioReq::Frame { seq: 1, payload: frame.clone() }), AudioRep::Played { seq: 1 });
        assert!(matches!(n.handle(AudioReq::Frame { seq: 1, payload: frame.clone() }), AudioRep::Refused(_)));
        n.handle(AudioReq::HangUp { t: 30.0, by: "staff-2".into() });
        assert!(matches!(n.handle(AudioReq::Frame { seq: 2, payload: frame }), AudioRep::Refused(_)));
    }
}

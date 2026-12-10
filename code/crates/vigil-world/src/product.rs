//! The world's only link to the product. The simulator side of vigil-world
//! produces sensor data; every product call (camera perception, radar
//! breathing pipelines, care rules, robot mission) goes through a
//! vigil_nodes ProductBus: the nodes in this process (LocalBus, the default)
//! or the node processes on QNX behind the gateway (TcpBus). Both run the
//! same node code, so a recording made either way can be compared one-for-one.

use crate::radar_link::RadarDspPort;
use vigil_core::radar::{RadarConfig, RadarFrame};
use vigil_nodes::bus::ProductBus;
use vigil_nodes::msg::{CeilingRep, CeilingReq, RobotRep, RobotReq};
use vigil_nodes::radar_dsp::RadarDspOut;

/// A product call that failed stops the run: the link is part of the system
/// under test, and a run that silently skipped product calls would mean nothing.
pub fn link<T>(r: std::io::Result<T>, what: &str) -> T {
    r.unwrap_or_else(|e| panic!("product bus: {what}: {e}"))
}

/// Which node a radar's pipeline runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadarUnit {
    /// The room node's 60 GHz radar.
    Ceiling,
    /// The robot's head radar.
    Robot,
}

/// A radar channel's pipeline, on its node, over the bus.
pub struct BusRadar<'a> {
    pub bus: &'a mut dyn ProductBus,
    pub unit: RadarUnit,
}

impl BusRadar<'_> {
    /// Start the pipeline for `channel`'s radar configuration.
    pub fn configure_for(&mut self, channel: &crate::radar_link::RadarChannel) {
        RadarDspPort::configure(self, channel.config().clone());
    }
}

impl RadarDspPort for BusRadar<'_> {
    fn configure(&mut self, cfg: RadarConfig) {
        let ok = match self.unit {
            RadarUnit::Ceiling => matches!(link(self.bus.ceiling(CeilingReq::Configure(cfg)), "ceiling radar configure").rep, CeilingRep::Configured),
            RadarUnit::Robot => matches!(link(self.bus.robot(RobotReq::RadarConfigure(cfg)), "head radar configure").rep, RobotRep::Configured),
        };
        assert!(ok, "product bus: {:?} radar did not acknowledge its configuration", self.unit);
    }

    fn push(&mut self, frame: RadarFrame) -> RadarDspOut {
        match self.unit {
            RadarUnit::Ceiling => match link(self.bus.ceiling(CeilingReq::Radar(frame)), "ceiling radar frame").rep {
                CeilingRep::Radar(out) => out,
                other => panic!("product bus: ceiling radar frame: unexpected reply {other:?}"),
            },
            RadarUnit::Robot => match link(self.bus.robot(RobotReq::Radar(frame)), "head radar frame").rep {
                RobotRep::Radar(out) => out,
                other => panic!("product bus: head radar frame: unexpected reply {other:?}"),
            },
        }
    }
}

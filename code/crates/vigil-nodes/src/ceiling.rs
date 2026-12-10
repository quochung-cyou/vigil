//! The room (ceiling) node: the 60 GHz radar breathing pipeline and the IR
//! camera perception (vigil-radar and vigil-perception, unchanged), and the
//! night's sleep and behaviour insights (vigil-insights), which every
//! perception result and breathing estimate feeds once configured.

use crate::insights_node::InsightsNode;
use crate::msg::{CeilingRep, CeilingReq};
use crate::node::Node;
use crate::perception_node::PerceptionNode;
use crate::radar_dsp::RadarDsp;

#[derive(Default)]
pub struct CeilingNode {
    pub(crate) radar: RadarDsp,
    pub(crate) perception: PerceptionNode,
    pub(crate) insights: InsightsNode,
}

impl Node for CeilingNode {
    type Req = CeilingReq;
    type Rep = CeilingRep;

    fn handle(&mut self, req: CeilingReq) -> CeilingRep {
        match req {
            CeilingReq::Configure(cfg) => {
                self.radar.configure(cfg);
                CeilingRep::Configured
            }
            CeilingReq::Radar(frame) => {
                let out = self.radar.push(&frame);
                if let Some(e) = &out.estimate {
                    self.insights.breathing(e.t.as_secs_f64(), e.rate_bpm, e.flag);
                }
                CeilingRep::Radar(out)
            }
            CeilingReq::PerceptionConfigure(setup) => CeilingRep::PerceptionConfigured(self.perception.configure(setup)),
            CeilingReq::Camera { t, pixels } => {
                let out = self.perception.perceive(t, &pixels);
                if let Ok(o) = &out {
                    self.insights.perception(t, &o.frame);
                }
                CeilingRep::Camera(out)
            }
            CeilingReq::InsightsConfigure(setup) => CeilingRep::InsightsConfigured(self.insights.configure(setup)),
            // Accepted and not used (see CeilingReq::InsightsEvent).
            CeilingReq::InsightsEvent(_) => CeilingRep::InsightsAck,
            CeilingReq::InsightsStatus => CeilingRep::InsightsStatus(self.insights.status()),
            CeilingReq::InsightsFinish => CeilingRep::InsightsReport(self.insights.finish()),
        }
    }
}

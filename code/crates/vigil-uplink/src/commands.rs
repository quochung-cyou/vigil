//! The staff commands the cloud holds for this site's room nodes, as the gateway
//! last heard them, and the cloud's clock (docs/devices/UPLINK.md).
//!
//! Every uplink answer lists every command of the site's nodes not answered yet
//! (`UplinkAck.commands`), so the newest answer replaces what the box holds.
//! The gateway only carries them: a room node asks for its own over the site
//! link and checks each before anything reaches its care rules (vigil-nodes
//! command.rs), so the gateway can neither forge, redirect nor replay one.
//!
//! The cloud's clock comes from the answer's `Date` (one-second resolution).
//! The box keeps it with the gateway's monotonic time it arrived, so "the
//! cloud's time now" is that plus the time since, whatever the gateway's own
//! wall clock says. It goes stale after `CLOUD_TIME_FRESH` without an answer:
//! then the nodes get none, and refuse commands rather than guess the time.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vigil_contract::NodeCommand;

/// How long a cloud time read from an answer stays good [D]. The gateway hears from
/// the cloud at least every `Policy::command_poll_ms` while it can reach it; a
/// monotonic clock drifts well under a second in this time (a crystal of ±50 ppm
/// drifts 0.03 s in 10 min), far inside the 15 min a command lives.
pub const CLOUD_TIME_FRESH: Duration = Duration::from_secs(600);

#[derive(Default)]
struct Inner {
    by_target: HashMap<String, Vec<NodeCommand>>,
    cloud: Option<(i64, Instant)>,
}

/// Shared between the sender (which fills it) and the site link (which serves it).
#[derive(Clone, Default)]
pub struct CommandBox(Arc<Mutex<Inner>>);

impl CommandBox {
    pub fn new() -> CommandBox {
        CommandBox::default()
    }

    /// The commands of one answer, and its `Date` (ms since the Unix epoch), if any.
    pub fn update(&self, commands: &[NodeCommand], cloud_ms: Option<i64>) {
        let mut by_target: HashMap<String, Vec<NodeCommand>> = HashMap::new();
        for c in commands {
            by_target.entry(c.body.target.clone()).or_default().push(c.clone());
        }
        for list in by_target.values_mut() {
            list.sort_by_key(|c| (c.body.claim, c.body.seq));
        }
        let mut g = self.0.lock().unwrap();
        g.by_target = by_target;
        if let Some(ms) = cloud_ms {
            g.cloud = Some((ms, Instant::now()));
        }
    }

    /// The commands held for `serial`, and the cloud's clock now if it is fresh.
    pub fn for_target(&self, serial: &str) -> (Vec<NodeCommand>, Option<i64>) {
        let g = self.0.lock().unwrap();
        let cloud = g.cloud.and_then(|(ms, at)| {
            let since = at.elapsed();
            (since <= CLOUD_TIME_FRESH).then(|| ms + since.as_millis() as i64)
        });
        (g.by_target.get(serial).cloned().unwrap_or_default(), cloud)
    }

    /// How many commands are held, for the status.
    pub fn len(&self) -> usize {
        self.0.lock().unwrap().by_target.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::node_command_vector as v;

    fn cmd(target: &str, seq: u64) -> NodeCommand {
        let mut b = v::body();
        b.target = target.into();
        b.seq = seq;
        NodeCommand { body: b, sig: String::new() }
    }

    #[test]
    fn each_node_gets_only_its_own_in_order_and_the_newest_answer_replaces_the_box() {
        let b = CommandBox::new();
        assert_eq!(b.for_target("VRN-A"), (vec![], None), "nothing heard yet: no cloud time");
        b.update(&[cmd("VRN-A", 3), cmd("VRN-B", 1), cmd("VRN-A", 2)], Some(1_000_000));
        let (a, now) = b.for_target("VRN-A");
        assert_eq!(a.iter().map(|c| c.body.seq).collect::<Vec<_>>(), [2, 3]);
        assert!(now.is_some_and(|n| (1_000_000..1_001_000).contains(&n)));
        assert_eq!(b.for_target("VRN-B").0.len(), 1);
        // The next answer no longer lists A's commands (A answered them): they are gone.
        b.update(&[cmd("VRN-B", 2)], None);
        assert!(b.for_target("VRN-A").0.is_empty());
        assert_eq!(b.len(), 1);
        assert!(b.for_target("VRN-A").1.is_some(), "an answer without a Date keeps the last cloud time");
    }
}

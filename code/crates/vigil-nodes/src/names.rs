//! Service names the nodes attach under (QNX `name_attach`, Linux socket names).

pub const CEILING: &str = "vigil-ceiling-1";
pub const CARE: &str = "vigil-care";
pub const ROBOT: &str = "vigil-robot";
/// The room-node runtime's input: camera and radar frames from camd or, in the HIL, the gateway.
pub const ROOM_FEED: &str = "vigil-room-feed";

/// Default TCP port of the gateway (forwarded by code/tools/qnx/vm.sh).
pub const GATEWAY_PORT: u16 = 7701;

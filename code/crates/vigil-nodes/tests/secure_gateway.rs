//! The real gateway over the Noise IK link: an allowed host gets answers, a
//! host with an unknown key and a host that pinned the wrong gateway key get none.

use vigil_nodes::bus::{IpcBus, TcpBus};
use vigil_nodes::gateway::Gateway;
use vigil_nodes::msg::{HostRep, HostReq};
use vigil_nodes::secure::generate_keypair;

#[test]
fn only_an_allowed_host_talking_to_the_pinned_gateway_gets_through() {
    let gw = generate_keypair().unwrap();
    let host = generate_keypair().unwrap();
    let stranger = generate_keypair().unwrap();
    let addr = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let ns = std::env::temp_dir().join(format!("vigil-secure-gw-{}", std::process::id()));
    std::fs::create_dir_all(&ns).unwrap();
    let (gw_priv, allowed) = (gw.private.clone(), vec![host.public.clone()]);
    let a = addr.to_string();
    std::thread::spawn(move || Gateway::new(IpcBus::new(Some(&ns))).serve_tcp_secure(&a, &gw_priv, &allowed));
    let connect = |private: &[u8], gateway_public: &[u8]| {
        for _ in 0..100 {
            match TcpBus::connect_secure(&addr.to_string(), private, gateway_public) {
                Ok(b) => return Ok(b),
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => std::thread::sleep(std::time::Duration::from_millis(20)),
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::other("gateway did not start"))
    };
    let mut bus = connect(&host.private, &gw.public).unwrap();
    let (rep, _) = bus.request(&HostReq::Ping).unwrap();
    assert!(matches!(rep, HostRep::Pong { .. }), "{rep:?}");
    drop(bus);
    // A host not on the allow-list: the gateway drops it after the handshake.
    let refused = connect(&stranger.private, &gw.public).and_then(|mut b| b.request(&HostReq::Ping));
    assert!(refused.is_err(), "an unknown host must get no reply");
    // A host that pinned a different gateway key cannot complete the handshake.
    let wrong = connect(&host.private, &stranger.public).and_then(|mut b| b.request(&HostReq::Ping));
    assert!(wrong.is_err());
}

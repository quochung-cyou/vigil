//! Exactly once across dropped links. A proxy between the host and the gateway
//! cuts the TCP connection part-way through requests and replies; the TcpBus
//! reconnects and resends, the gateway answers a resend with the reply it
//! kept, and the bus script still gives LocalBus's replies bit for bit, with
//! every request run on the nodes exactly once. Also: two hosts never see each
//! other's kept replies, a stale or skipped seq is refused, and frames far
//! larger than a socket buffer cross TCP and vigil-ipc intact.

mod common;

use common::{frames_for, free_addr, ns_dir, script, script_requests, spawn_nodes, wait_connect};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use vigil_nodes::bus::{IpcBus, LocalBus, ProductBus, TcpBus};
use vigil_nodes::gateway::{Gateway, GatewayCounters};
use vigil_nodes::msg::{CeilingReq, HostRep, HostReq};
use vigil_nodes::names;

/// A test that cannot reconnect fails within this, rather than the 30 min a QNX run allows.
const WINDOW: std::time::Duration = std::time::Duration::from_secs(60);
use vigil_nodes::secure::{generate_keypair, SecureStream};

/// Forward `from` to `to` until the connection's byte budget runs out; then
/// pass on only what is left of the budget and cut both directions, part-way
/// through whatever message was in flight.
fn pump(mut from: TcpStream, mut to: TcpStream, left: Arc<AtomicUsize>, cut: Arc<AtomicBool>, cuts: Arc<AtomicUsize>) {
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            let n = match from.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            // Each direction has its own budget and only this thread spends it.
            let before = left.load(Ordering::SeqCst);
            left.store(before.saturating_sub(n), Ordering::SeqCst);
            let pass = before.min(n);
            if pass > 0 && to.write_all(&buf[..pass]).is_err() {
                break;
            }
            if pass < n {
                if !cut.swap(true, Ordering::SeqCst) {
                    cuts.fetch_add(1, Ordering::SeqCst);
                }
                break;
            }
        }
        let _ = from.shutdown(Shutdown::Both);
        let _ = to.shutdown(Shutdown::Both);
    });
}

/// A proxy to `upstream` that cuts every connection part-way through a
/// message. Even connections are cut in a request, after `up + k * step` bytes
/// host to gateway (the gateway never runs it); odd ones in a reply, after
/// `down + k * step / 8` bytes gateway to host (the gateway ran the request,
/// the host never gets the reply). k counts connections, so the cuts move
/// through the messages. Returns its address and the number of cuts made.
fn cutting_proxy(upstream: String, up: usize, down: usize, step: usize) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let cuts = Arc::new(AtomicUsize::new(0));
    let c = cuts.clone();
    thread::spawn(move || {
        for (k, client) in listener.incoming().enumerate() {
            let client = client.unwrap();
            let server = wait_connect(|| TcpStream::connect(&upstream));
            let (to_gateway, to_host) =
                if k % 2 == 0 { (up + k * step, usize::MAX) } else { (usize::MAX, down + k * step / 8) };
            let cut = Arc::new(AtomicBool::new(false));
            let budget = |b: usize| Arc::new(AtomicUsize::new(b));
            pump(client.try_clone().unwrap(), server.try_clone().unwrap(), budget(to_gateway), cut.clone(), c.clone());
            pump(server, client, budget(to_host), cut, c.clone());
        }
    });
    (addr, cuts)
}

/// Nodes and a plaintext gateway; returns the gateway's address and counters.
fn plain_gateway() -> (String, Arc<GatewayCounters>) {
    let dir = ns_dir();
    spawn_nodes(&dir);
    let gw = Gateway::new(IpcBus::new(Some(&dir)));
    let counters = gw.counters();
    let addr = free_addr();
    let a = addr.clone();
    thread::spawn(move || {
        let mut gw = gw;
        gw.serve_tcp(&a)
    });
    (addr, counters)
}

/// Nodes and a Noise IK gateway allowing `hosts`; returns its address, public key and counters.
fn secure_gateway(hosts: Vec<Vec<u8>>) -> (String, Vec<u8>, Arc<GatewayCounters>) {
    let dir = ns_dir();
    spawn_nodes(&dir);
    let key = generate_keypair().unwrap();
    let gw = Gateway::new(IpcBus::new(Some(&dir)));
    let counters = gw.counters();
    let addr = free_addr();
    let (a, private) = (addr.clone(), key.private.clone());
    thread::spawn(move || {
        let mut gw = gw;
        gw.serve_tcp_secure(&a, &private, &hosts)
    });
    (addr, key.public, counters)
}

fn check_cut_run(local: &str, got: &str, cuts: usize, reconnects: u64, counters: &GatewayCounters) {
    assert_eq!(local, got, "replies through a cutting link differ from LocalBus");
    assert!(cuts >= 10, "the proxy cut the link only {cuts} times");
    assert!(reconnects as usize >= cuts - 1, "{reconnects} reconnects for {cuts} cuts");
    // Each request ran on the nodes once; some replies were lost after the run
    // and came from the gateway's kept reply instead.
    assert_eq!(counters.executed.load(Ordering::SeqCst), script_requests() as u64, "a request ran twice or not at all");
    assert!(counters.resent.load(Ordering::SeqCst) >= 1, "no cut fell between a run and its reply");
}

#[test]
fn a_cut_plaintext_link_loses_and_repeats_nothing() {
    let local = script(&mut LocalBus::default());
    let (gw, counters) = plain_gateway();
    let (proxy, cuts) = cutting_proxy(gw, 40_000, 3_000, 7_919);
    let mut bus = wait_connect(|| TcpBus::connect(&proxy)).reconnect_window(WINDOW);
    let reconnects = bus.reconnect_counter();
    let got = script(&mut bus);
    check_cut_run(&local, &got, cuts.load(Ordering::SeqCst), reconnects.load(Ordering::SeqCst), &counters);
}

#[test]
fn a_cut_secure_link_loses_and_repeats_nothing() {
    let local = script(&mut LocalBus::default());
    let host = generate_keypair().unwrap();
    let (gw, gw_public, counters) = secure_gateway(vec![host.public.clone()]);
    let (proxy, cuts) = cutting_proxy(gw, 40_000, 3_000, 7_919);
    let mut bus = wait_connect(|| TcpBus::connect_secure(&proxy, &host.private, &gw_public)).reconnect_window(WINDOW);
    let reconnects = bus.reconnect_counter();
    let got = script(&mut bus);
    check_cut_run(&local, &got, cuts.load(Ordering::SeqCst), reconnects.load(Ordering::SeqCst), &counters);
}

/// A raw Noise client: one Once envelope out, its reply back, then hang up.
fn once(addr: &str, private: &[u8], gw_public: &[u8], session: u64, seq: u64, req: HostReq) -> HostRep {
    let stream = wait_connect(|| TcpStream::connect(addr));
    let mut s = SecureStream::initiate(stream, private, gw_public).unwrap();
    s.write_frame(&HostReq::Once { session, seq, req: Box::new(req) }).unwrap();
    s.read_frame().unwrap()
}

#[test]
fn two_hosts_with_the_same_session_and_seq_each_get_their_own_reply() {
    let (a, b) = (generate_keypair().unwrap(), generate_keypair().unwrap());
    let (gw, gw_public, counters) = secure_gateway(vec![a.public.clone(), b.public.clone()]);
    let bench = HostReq::IpcBench { payload: 16, count: 1 };
    let first_a = once(&gw, &a.private, &gw_public, 7, 1, HostReq::Ping);
    let first_b = once(&gw, &b.private, &gw_public, 7, 1, bench.clone());
    assert!(matches!(&first_a, HostRep::Once { seq: 1, rep } if matches!(**rep, HostRep::Pong { .. })), "{first_a:?}");
    assert!(matches!(&first_b, HostRep::Once { seq: 1, rep } if matches!(**rep, HostRep::IpcBench { .. })), "{first_b:?}");
    // Each host resends after a reconnect: its own kept reply, nothing runs again.
    let again_a = once(&gw, &a.private, &gw_public, 7, 1, HostReq::Ping);
    let again_b = once(&gw, &b.private, &gw_public, 7, 1, bench);
    assert_eq!(again_a, first_a);
    assert_eq!(again_b, first_b);
    assert_eq!(counters.executed.load(Ordering::SeqCst), 2);
    assert_eq!(counters.resent.load(Ordering::SeqCst), 2);
}

#[test]
fn a_stale_or_skipped_seq_is_refused_and_nested_once_too() {
    let host = generate_keypair().unwrap();
    let (gw, gw_public, counters) = secure_gateway(vec![host.public.clone()]);
    let k = &host.private;
    assert!(matches!(once(&gw, k, &gw_public, 9, 1, HostReq::Ping), HostRep::Once { seq: 1, .. }));
    assert!(matches!(once(&gw, k, &gw_public, 9, 2, HostReq::Ping), HostRep::Once { seq: 2, .. }));
    for seq in [1, 4] {
        match once(&gw, k, &gw_public, 9, seq, HostReq::Ping) {
            HostRep::Error(e) => assert!(e.contains("out of order"), "{e}"),
            other => panic!("seq {seq} after 2 must be refused: {other:?}"),
        }
    }
    let nested = HostReq::Once { session: 9, seq: 3, req: Box::new(HostReq::Ping) };
    assert!(matches!(once(&gw, k, &gw_public, 9, 3, nested), HostRep::Error(_)));
    assert_eq!(counters.executed.load(Ordering::SeqCst), 2);
}

#[test]
fn frames_larger_than_a_socket_buffer_cross_tcp_and_ipc_intact() {
    // Over TCP: one batch of several MB of radar frames, on both kinds of link,
    // equal to the same frames one call at a time in-process.
    // About 6 MiB: far over a socket buffer, under the 8 MiB frame limit.
    let (cfg, all) = frames_for(240.0);
    let per = postcard::to_allocvec(&HostReq::Ceiling(CeilingReq::Radar(all[0].clone()))).unwrap().len();
    let frames: Vec<_> = all.into_iter().take((6 << 20) / per).collect();
    let batch = HostReq::Batch(frames.iter().cloned().map(|f| HostReq::Ceiling(CeilingReq::Radar(f))).collect());
    let bytes = postcard::to_allocvec(&batch).unwrap().len();
    assert!(bytes > 4 << 20 && bytes < vigil_nodes::wire::MAX_FRAME, "the batch is {bytes} bytes");
    let mut local = LocalBus::default();
    local.ceiling(CeilingReq::Configure(cfg.clone())).unwrap();
    let want: Vec<_> = frames.iter().map(|f| local.ceiling(CeilingReq::Radar(f.clone())).unwrap().rep).collect();
    let host = generate_keypair().unwrap();
    let (secure, gw_public, _) = secure_gateway(vec![host.public.clone()]);
    let (plain, _) = plain_gateway();
    let buses: Vec<Box<dyn ProductBus>> = vec![
        Box::new(wait_connect(|| TcpBus::connect(&plain))),
        Box::new(wait_connect(|| TcpBus::connect_secure(&secure, &host.private, &gw_public))),
    ];
    for mut bus in buses {
        bus.ceiling(CeilingReq::Configure(cfg.clone())).unwrap();
        let got: Vec<_> = bus.ceiling_batch(frames.iter().cloned().map(CeilingReq::Radar).collect()).unwrap().into_iter().map(|t| t.rep).collect();
        assert_eq!(want, got, "a {bytes}-byte batch came back different");
    }
    // Over vigil-ipc: a 1,000,000-byte echo, several times a Unix socket's buffer.
    let dir = ns_dir();
    spawn_nodes(&dir);
    let round_trips = IpcBus::new(Some(&dir)).echo_bench(names::CEILING, 1_000_000, 3).unwrap();
    assert_eq!(round_trips.len(), 3);
}

// ---- links that stall without closing --------------------------------------
//
// QEMU's user-mode network (and a real site network) can stop carrying a
// connection without closing it. The host's reply timeout and the gateway's
// idle timeout must free both ends, and exactly once must still hold.

use std::time::Duration;

/// The gateway's idle timeout and the host's reply timeout in these tests.
const IDLE: Duration = Duration::from_secs(1);
const REPLY: Duration = Duration::from_secs(2);

/// Nodes (`spawn` serves them in `dir`) and a gateway with idle timeout `idle`,
/// plaintext, or Noise IK allowing `hosts` (then its public key is returned).
fn gateway_with(spawn: impl FnOnce(&std::path::Path), idle: Duration, hosts: Option<Vec<Vec<u8>>>) -> (String, Option<Vec<u8>>, Arc<GatewayCounters>) {
    let dir = ns_dir();
    spawn(&dir);
    let gw = Gateway::new(IpcBus::new(Some(&dir))).idle_timeout(idle);
    let counters = gw.counters();
    let addr = free_addr();
    let a = addr.clone();
    let public = match hosts {
        None => {
            thread::spawn(move || {
                let mut gw = gw;
                gw.serve_tcp(&a)
            });
            None
        }
        Some(hosts) => {
            let key = generate_keypair().unwrap();
            let private = key.private.clone();
            thread::spawn(move || {
                let mut gw = gw;
                gw.serve_tcp_secure(&a, &private, &hosts)
            });
            Some(key.public)
        }
    };
    (addr, public, counters)
}

/// How a pump behaves once its connection has stalled.
#[derive(Clone, Copy)]
enum Stall {
    /// Keep reading and drop everything; close nothing. The far end's writes
    /// succeed and its reads wait, as when a network stops delivering.
    Silent,
    /// Stop reading `from` (its sender's buffers fill, so its writes block)
    /// and close `to` (its reader sees the link end at once).
    BlockSenderCloseReader,
}

/// Forward `from` to `to` until the connection stalls: when this direction's
/// budget runs out, or the other direction's did. A stalled pump forwards
/// nothing more, and every socket it does not close stays open to the end
/// of the test, the way a stalled network holds a connection.
fn stall_pump(mut from: TcpStream, mut to: TcpStream, mut left: usize, stalled: Arc<AtomicBool>, stalls: Arc<AtomicUsize>, how: Stall) {
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            if stalled.load(Ordering::SeqCst) && matches!(how, Stall::BlockSenderCloseReader) {
                let _ = to.shutdown(Shutdown::Both);
                break;
            }
            let n = match from.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            if stalled.load(Ordering::SeqCst) {
                continue;
            }
            let pass = left.min(n);
            if pass > 0 && to.write_all(&buf[..pass]).is_err() {
                break;
            }
            left -= pass;
            if pass < n && !stalled.swap(true, Ordering::SeqCst) {
                stalls.fetch_add(1, Ordering::SeqCst);
            }
        }
        if stalled.load(Ordering::SeqCst) {
            std::mem::forget(from);
            std::mem::forget(to);
        } else {
            let _ = from.shutdown(Shutdown::Both);
            let _ = to.shutdown(Shutdown::Both);
        }
    });
}

/// A proxy to `upstream` whose connections stall instead of closing: the k-th
/// stalls in the request direction after `up + k * step` bytes when k is even,
/// in the reply direction after `down + k * step / 8` bytes when k is odd
/// (after the gateway ran the request). Returns its address and the stalls made.
fn stalling_proxy(upstream: String, up: usize, down: usize, step: usize) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let stalls = Arc::new(AtomicUsize::new(0));
    let s = stalls.clone();
    thread::spawn(move || {
        for (k, client) in listener.incoming().enumerate() {
            let client = client.unwrap();
            let server = wait_connect(|| TcpStream::connect(&upstream));
            let (to_gateway, to_host) = if k % 2 == 0 { (up + k * step, usize::MAX) } else { (usize::MAX, down + k * step / 8) };
            let stalled = Arc::new(AtomicBool::new(false));
            stall_pump(client.try_clone().unwrap(), server.try_clone().unwrap(), to_gateway, stalled.clone(), s.clone(), Stall::Silent);
            stall_pump(server, client, to_host, stalled, s.clone(), Stall::Silent);
        }
    });
    (addr, stalls)
}

fn check_stall_run(local: &str, got: &str, stalls: usize, reconnects: u64, counters: &GatewayCounters) {
    assert_eq!(local, got, "replies through a stalling link differ from LocalBus");
    assert!(stalls >= 4, "the proxy stalled the link only {stalls} times");
    assert!(reconnects as usize >= stalls - 1, "{reconnects} reconnects for {stalls} stalls");
    assert_eq!(counters.executed.load(Ordering::SeqCst), script_requests() as u64, "a request ran twice or not at all");
    assert!(counters.resent.load(Ordering::SeqCst) >= 1, "no stall fell between a run and its reply");
    assert!(counters.idle_closes.load(Ordering::SeqCst) >= 1, "the gateway never freed itself from a stalled connection");
}

#[test]
fn a_stalled_plaintext_link_is_freed_on_both_ends_and_loses_and_repeats_nothing() {
    let local = script(&mut LocalBus::default());
    let (gw, _, counters) = gateway_with(spawn_nodes, IDLE, None);
    let (proxy, stalls) = stalling_proxy(gw, 100_000, 4_000, 50_000);
    let mut bus = wait_connect(|| TcpBus::connect(&proxy)).reconnect_window(WINDOW).reply_timeout(REPLY).unwrap();
    let reconnects = bus.reconnect_counter();
    let got = script(&mut bus);
    check_stall_run(&local, &got, stalls.load(Ordering::SeqCst), reconnects.load(Ordering::SeqCst), &counters);
}

#[test]
fn a_stalled_secure_link_is_freed_on_both_ends_and_loses_and_repeats_nothing() {
    let local = script(&mut LocalBus::default());
    let host = generate_keypair().unwrap();
    let (gw, public, counters) = gateway_with(spawn_nodes, IDLE, Some(vec![host.public.clone()]));
    let (proxy, stalls) = stalling_proxy(gw, 100_000, 4_000, 50_000);
    let gw_public = public.unwrap();
    let mut bus = wait_connect(|| TcpBus::connect_secure(&proxy, &host.private, &gw_public)).reconnect_window(WINDOW).reply_timeout(REPLY).unwrap();
    let reconnects = bus.reconnect_counter();
    let got = script(&mut bus);
    check_stall_run(&local, &got, stalls.load(Ordering::SeqCst), reconnects.load(Ordering::SeqCst), &counters);
}

/// Shrink a socket's receive buffer (so a peer that stops reading fills fast).
fn small_receive_buffer(s: &TcpStream) {
    use std::os::fd::AsRawFd;
    let size: libc::c_int = 4096;
    let rc = unsafe {
        libc::setsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_RCVBUF, (&size as *const libc::c_int).cast(), std::mem::size_of::<libc::c_int>() as libc::socklen_t)
    };
    assert_eq!(rc, 0, "SO_RCVBUF: {}", io::Error::last_os_error());
}

use std::io;

/// One frame off `from` as it came (wire.rs: a u32 little-endian length, then postcard).
fn read_raw_frame(from: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut frame = vec![0u8; 4];
    from.read_exact(&mut frame)?;
    let n = u32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
    frame.resize(4 + n, 0);
    from.read_exact(&mut frame[4..])?;
    Ok(frame)
}

/// Pings in the request: the gateway answers each itself, so the reply (about
/// 476 kB) is ready as soon as the request is read, on any host.
const PINGS: usize = 34_000;

#[test]
fn a_reply_the_network_stops_taking_frees_the_gateway_and_is_resent_from_its_cache() {
    // The first connection carries the request; then the network stops taking
    // the reply (a batch of Pongs, about 476 kB) and the host's side of that
    // connection ends. The host reconnects at once, but the gateway serves one
    // connection at a time, so only its timeouts free it from the first. The
    // resend on the second gets the kept reply, without a second run.
    // Which timeout frees it is the kernel's call: if the reply exceeds the
    // send buffer, the write blocks and the write timeout ends it (on
    // loopback Linux sizes that buffer at about 1.3 MB on connect, so this
    // reply fits); otherwise the write completes and the idle timeout ends it.
    // With neither, the gateway would stay on the dead connection and the host
    // would give up after WINDOW.
    //
    // Only those two timeouts may decide the counts, however slow the host:
    // - The request needs no node, so nothing runs while the host's reply
    //   timeout does. (A 20,000-round-trip IPC benchmark took over 60 s at
    //   host load 190-250 at nice 19; the host's timeout fired before any
    //   reply byte, and the reply never met the stall.)
    // - The proxy takes each request whole before it connects to the gateway.
    //   The gateway's idle timeout starts when it accepts, so the request is
    //   in its socket by then (the write follows the connect in one thread).
    // - On the resend's connection the proxy ends the request direction after
    //   the resend, so after its reply the gateway reads the end of the
    //   connection at once. Otherwise its idle timeout would close that
    //   connection 1 s later, and a test thread slower than that would count
    //   a second freeing.
    let (gw, _, counters) = gateway_with(|_: &std::path::Path| {}, IDLE, None);
    let request = HostReq::Batch(vec![HostReq::Ping; PINGS]);
    // The gateway's own answer, from the same code in-process.
    let want = Gateway::new(IpcBus::new(None)).handle(request.clone());
    let reply_bytes = postcard::to_allocvec(&want).unwrap().len();
    assert!(reply_bytes > 400_000, "the reply is {reply_bytes} bytes");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = listener.local_addr().unwrap().to_string();
    let stalls = Arc::new(AtomicUsize::new(0));
    let s = stalls.clone();
    thread::spawn(move || {
        for (k, client) in listener.incoming().enumerate() {
            let mut client = client.unwrap();
            let frame = read_raw_frame(&mut client).unwrap();
            let mut server = wait_connect(|| TcpStream::connect(&gw));
            if k == 0 {
                small_receive_buffer(&server);
            }
            server.write_all(&frame).unwrap();
            let stalled = Arc::new(AtomicBool::new(false));
            if k == 0 {
                stall_pump(client.try_clone().unwrap(), server.try_clone().unwrap(), usize::MAX, stalled.clone(), s.clone(), Stall::Silent);
                // After the reply's first bytes: stop reading the gateway, end the host's side.
                stall_pump(server, client, 1024, stalled, s.clone(), Stall::BlockSenderCloseReader);
            } else {
                server.shutdown(Shutdown::Write).unwrap();
                stall_pump(server, client, usize::MAX, stalled, s.clone(), Stall::Silent);
            }
        }
    });
    // A reply timeout far above any wait here (the longest is the gateway's
    // 1 s on the stalled connection): only a guard against a hang.
    let mut bus = wait_connect(|| TcpBus::connect(&proxy)).reconnect_window(WINDOW).reply_timeout(WINDOW).unwrap();
    let (rep, _) = bus.request(&request).unwrap();
    assert!(rep == want, "the reply differs from the gateway's answer to the batch");
    assert_eq!(stalls.load(Ordering::SeqCst), 1);
    let freed = counters.stalled_writes.load(Ordering::SeqCst) + counters.idle_closes.load(Ordering::SeqCst);
    assert_eq!(freed, 1, "the gateway was not freed from the stalled connection exactly once");
    assert_eq!(counters.executed.load(Ordering::SeqCst), 1, "the batch ran twice");
    assert_eq!(counters.resent.load(Ordering::SeqCst), 1, "the reply did not come from the cache");
    assert_eq!(bus.reconnect_counter().load(Ordering::SeqCst), 1);
}

/// The ceiling node, taking `delay` over every request: a slow inference.
struct SlowCeiling {
    inner: vigil_nodes::ceiling::CeilingNode,
    delay: Duration,
}

impl vigil_nodes::node::Node for SlowCeiling {
    type Req = CeilingReq;
    type Rep = vigil_nodes::msg::CeilingRep;
    fn handle(&mut self, req: CeilingReq) -> Self::Rep {
        thread::sleep(self.delay);
        self.inner.handle(req)
    }
}

#[test]
fn a_reply_slower_than_the_gateways_idle_timeout_but_inside_the_hosts_arrives_once() {
    // The gateway's idle timeout only runs while it waits for a request, never
    // while a request runs: a 2 s request with a 1 s idle timeout and a 3 s
    // reply timeout (as a slow TCG inference against the 120 s / 300 s
    // defaults) gives its reply on the same connection, run once, no resend.
    let delay = 2 * IDLE;
    let spawn = move |dir: &std::path::Path| {
        let (a, b, c) = (dir.to_path_buf(), dir.to_path_buf(), dir.to_path_buf());
        thread::spawn(move || vigil_nodes::serve::serve(names::CEILING, Some(&a), &mut SlowCeiling { inner: Default::default(), delay }));
        thread::spawn(move || vigil_nodes::serve::serve(names::CARE, Some(&b), &mut vigil_nodes::care::CareNode::default()));
        thread::spawn(move || vigil_nodes::serve::serve(names::ROBOT, Some(&c), &mut vigil_nodes::robot::RobotNode::default()));
        for name in [names::CEILING, names::CARE, names::ROBOT] {
            wait_connect(|| vigil_ipc::Client::open_in(dir, name));
        }
    };
    let (gw, _, counters) = gateway_with(spawn, IDLE, None);
    let mut bus = wait_connect(|| TcpBus::connect(&gw)).reconnect_window(WINDOW).reply_timeout(delay + IDLE).unwrap();
    let (cfg, frames) = frames_for(1.0);
    let mut local = LocalBus::default();
    let mut want = vec![local.ceiling(CeilingReq::Configure(cfg.clone())).unwrap().rep];
    want.extend(frames.iter().take(2).map(|f| local.ceiling(CeilingReq::Radar(f.clone())).unwrap().rep));
    let mut got = vec![bus.ceiling(CeilingReq::Configure(cfg)).unwrap().rep];
    got.extend(frames.iter().take(2).map(|f| bus.ceiling(CeilingReq::Radar(f.clone())).unwrap().rep));
    assert_eq!(want, got);
    assert_eq!(counters.executed.load(Ordering::SeqCst), 3);
    assert_eq!(counters.resent.load(Ordering::SeqCst), 0, "a slow reply was taken for a lost one");
    assert_eq!(counters.idle_closes.load(Ordering::SeqCst), 0, "the gateway closed while a request ran");
    assert_eq!(bus.reconnect_counter().load(Ordering::SeqCst), 0);
}

#[test]
fn a_noise_link_idle_past_the_reopen_threshold_is_reopened_at_once_without_an_idle_close() {
    // Gateway idle 2 s, host reopen 1 s, a 1.5 s pause between requests: the
    // host closes its idle link before the gateway's idle close, so the
    // gateway goes back to accepting at once and the new handshake is served
    // immediately. If the host dialled before closing, the handshake would
    // wait behind the old connection until the gateway's 2 s idle close.
    let host = generate_keypair().unwrap();
    let (gw, public, counters) = gateway_with(spawn_nodes, 2 * IDLE, Some(vec![host.public.clone()]));
    let gw_public = public.unwrap();
    let mut bus = wait_connect(|| TcpBus::connect_secure(&gw, &host.private, &gw_public))
        .reconnect_window(WINDOW)
        .reply_timeout(WINDOW)
        .unwrap()
        .idle_reopen(IDLE);
    assert!(matches!(bus.request(&HostReq::Ping).unwrap().0, HostRep::Pong { .. }));
    thread::sleep(IDLE * 3 / 2);
    let t0 = std::time::Instant::now();
    assert!(matches!(bus.request(&HostReq::Ping).unwrap().0, HostRep::Pong { .. }));
    let took = t0.elapsed();
    assert!(took < IDLE, "the reopened link took {took:?}, as if it waited for the gateway's idle close");
    assert_eq!(counters.idle_closes.load(Ordering::SeqCst), 0, "the gateway closed an idle link the host should have reopened");
    assert_eq!(bus.reconnect_counter().load(Ordering::SeqCst), 0, "a reopen counted as a link fault");
}

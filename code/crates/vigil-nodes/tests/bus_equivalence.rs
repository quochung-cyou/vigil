//! The same requests through LocalBus, IpcBus (node servers over vigil-ipc)
//! and TcpBus (gateway over TCP, then IPC) give identical replies.

mod common;

use common::{care_script, frames, ns_dir, provision, script, spawn_nodes};
use std::thread;
use std::time::Duration;
use vigil_contract::EpisodeResolution;
use vigil_core::care::{EventKind, Severity};
use vigil_core::care::{MoveMethod, PostFallChecks};
use vigil_core::state::PersonState;
use vigil_nodes::bus::{IpcBus, LocalBus, ProductBus, TcpBus};
use vigil_nodes::gateway::Gateway;
use vigil_nodes::msg::{
    CareReq, CeilingReq, CommandOutcome, EpisodeKeyMsg, EpisodeMsg, MonoS, ObservationMsg, StaffActionKind, StaffActionMsg,
};

/// A care-node process outlives a host session; a Provision returns it to its
/// power-on behaviour, so a second session replays exactly like the first.
#[test]
fn a_provision_starts_the_care_node_afresh() {
    let dir = ns_dir();
    spawn_nodes(&dir);
    let mut bus = IpcBus::new(Some(&dir));
    provision(&mut bus);
    let first = care_script(&mut bus);
    assert!(first.contains("kind: Fall"), "the script raises alerts, so history matters");
    let carried_over = care_script(&mut bus);
    assert_ne!(first, carried_over, "without a new Provision the second session sees the first one's history");
    let boot_before = bus.care(CareReq::Episodes).unwrap().rep.episodes[0].boot;
    let rep = provision(&mut bus);
    assert!(rep.alerts.is_empty() && rep.confirmed.is_none() && rep.open_episode.is_none(), "{rep:?}");
    assert_eq!(first, care_script(&mut bus), "after a Provision the node behaves as at power-on");
    // ... in a later boot: the earlier session's episode keys are never reused.
    let boot_after = bus.care(CareReq::Episodes).unwrap().rep.episodes[0].boot;
    assert_eq!(boot_after, boot_before + 1);
}

#[test]
fn local_ipc_and_gateway_buses_reply_identically() {
    let local = script(&mut LocalBus::default());

    let dir = ns_dir();
    spawn_nodes(&dir);
    let ipc = script(&mut IpcBus::new(Some(&dir)));
    assert_eq!(local, ipc, "IpcBus differs from LocalBus");

    let dir2 = ns_dir();
    spawn_nodes(&dir2);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    drop(listener);
    let gw_dir = dir2.clone();
    let gw_addr = addr.clone();
    thread::spawn(move || Gateway::new(IpcBus::new(Some(&gw_dir))).serve_tcp(&gw_addr));
    let mut tcp = None;
    for _ in 0..200 {
        if let Ok(b) = TcpBus::connect(&addr) {
            tcp = Some(b);
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let mut tcp = tcp.expect("gateway up");
    let gateway = script(&mut tcp);
    assert_eq!(local, gateway, "TcpBus via the gateway differs from LocalBus");
    // The radar pipeline actually produced estimates in this script.
    assert!(local.contains("estimate: Some("), "no breathing estimate in the script");

    // Batched over the gateway (one TCP message per batch, one MsgSend per frame)
    // equals one call per frame in-process.
    let (cfg, frames) = frames();
    let mut seq = LocalBus::default();
    seq.ceiling(CeilingReq::Configure(cfg.clone())).unwrap();
    let want: Vec<_> = frames.iter().map(|f| seq.ceiling(CeilingReq::Radar(f.clone())).unwrap().rep).collect();
    tcp.ceiling(CeilingReq::Configure(cfg)).unwrap();
    let mut got = Vec::new();
    for chunk in frames.chunks(97) {
        let reqs = chunk.iter().cloned().map(CeilingReq::Radar).collect();
        got.extend(tcp.ceiling_batch(reqs).unwrap().into_iter().map(|t| t.rep));
    }
    assert_eq!(want, got, "batched gateway replies differ from per-call replies");
}

/// A night through the care node with the staff app's actions: a fall
/// (escalated, then arrived and resolved by staff), then a sit-up that ends
/// back in bed (auto-resolved). Returns the node's alarm episodes.
fn episode_script(bus: &mut dyn ProductBus) -> Vec<EpisodeMsg> {
    use PersonState as S;
    provision(bus);
    let state = |t: f32| match t {
        t if t < 3.0 => S::LyingInBed,
        t if t < 6.0 => S::SittingOnBedEdge,
        t if t < 9.0 => S::Standing,
        t if t < 150.0 => S::LyingOnFloor,
        t if t < 250.0 => S::LyingInBed,
        t if t < 253.0 => S::SittingOnBedEdge,
        _ => S::LyingInBed,
    };
    let staff = [(150.0, StaffActionKind::Arrive), (250.0, StaffActionKind::Resolve)];
    // The fall's post-fall checks [D: the script's carer found no signs].
    let checks = PostFallChecks {
        fracture_signs: false,
        spinal_injury_signs: false,
        moved: MoveMethod::StaffAssisted,
        medical_examination_by: "GP (morning visit)".into(),
        head_injury_suspected: false,
    };
    let mut open = None;
    // The records the node uplinked after each change.
    let mut updates: Vec<EpisodeMsg> = Vec::new();
    for k in 0..3400 {
        let t = k as f32 * 0.1;
        for &(at, action) in &staff {
            if (t - at).abs() < 1e-3 {
                let episode: EpisodeKeyMsg = open.expect("an episode is open");
                let at = MonoS::from_f32(at);
                let msg = StaffActionMsg {
                    t: at,
                    episode,
                    action,
                    post_fall: (action == StaffActionKind::Resolve).then(|| checks.clone()),
                    by: Some("staff-1".into()),
                    command_id: Some(StaffActionMsg::command_id("apt-1", episode.id, action, at)),
                };
                let rep = bus.care(CareReq::Staff(msg)).unwrap().rep;
                assert_eq!(rep.command, Some(CommandOutcome::Applied));
                updates.extend(rep.changed_episodes);
            }
        }
        let obs = ObservationMsg { t: MonoS::from_f32(t), clock_s: 7200.0 + t, state: state(t), aid_distance_m: Some(1.7), aid_distance_bound_m: None, resident_pos: None };
        let rep = bus.care(CareReq::Observe(obs)).unwrap().rep;
        open = rep.open_episode;
        updates.extend(rep.changed_episodes);
    }
    let episodes = bus.care(CareReq::Episodes).unwrap().rep.episodes;
    // Replayed in order, the uplinked records end as the node's episodes.
    let mut last: Vec<EpisodeMsg> = Vec::new();
    for u in updates {
        match last.iter_mut().find(|e| (e.boot, e.boot_nonce, e.id) == (u.boot, u.boot_nonce, u.id)) {
            Some(e) => *e = u,
            None => last.push(u),
        }
    }
    assert_eq!(last, episodes, "the uplinked records replay to the final episodes");
    episodes
}

#[test]
fn alarm_episodes_follow_the_staff_app_and_are_the_same_over_every_bus() {
    let eps = episode_script(&mut LocalBus::default());
    assert_eq!(eps.len(), 2, "{eps:#?}");
    let (fall, sit_up) = (&eps[0], &eps[1]);
    let head = fall.headlines.last().unwrap();
    assert_eq!((head.kind, head.severity), (EventKind::Fall, Severity::Alarm));
    let alarm_t = fall.raised.iter().find(|r| r.severity == Severity::Alarm).unwrap().t;
    let escalated = fall.escalated_t.expect("unacknowledged for 120 s");
    assert!((120.0..120.2).contains(&(escalated - alarm_t)), "escalated {escalated} s, alarm {alarm_t} s");
    assert_eq!((fall.acknowledged_t, fall.arrived_t, fall.resolved_t), (Some(MonoS::new(150.0)), Some(MonoS::new(150.0)), Some(MonoS::new(250.0))));
    assert_eq!(fall.resolution, Some(EpisodeResolution::Staff), "100 s back in bed does not close an Alarm");
    assert_eq!((fall.arrived_by.as_deref(), fall.resolved_by.as_deref()), (Some("staff-1"), Some("staff-1")));
    assert!(fall.post_fall.is_some() && fall.refused.is_empty());
    assert_eq!(fall.applied_commands, vec!["apt-1/1/arrive/150000", "apt-1/1/resolve/250000"]);
    assert!(sit_up.raised.iter().all(|r| r.severity == Severity::Alert));
    assert_eq!(sit_up.resolution, Some(EpisodeResolution::Auto));
    let resolved = sit_up.resolved_t.unwrap().secs();
    assert!((313.0..314.0).contains(&resolved), "60 s confirmed in bed from about 253.5 s: {resolved}");

    let dir = ns_dir();
    spawn_nodes(&dir);
    assert_eq!(eps, episode_script(&mut IpcBus::new(Some(&dir))), "the node processes record the same episodes");
}

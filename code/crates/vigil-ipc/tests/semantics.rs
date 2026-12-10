//! Send/receive/reply semantics of the backend in use (Unix sockets on Linux).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::thread;
use vigil_ipc::{decode, encode, Client, Server};

fn temp_ns(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vigil-ipc-test-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
enum Req {
    Add(i32, i32),
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
enum Rep {
    Sum(i32),
}

#[test]
fn typed_request_reply_round_trip() {
    let ns = temp_ns("rr");
    let mut server = Server::attach_in(&ns, "vigil/adder").unwrap();
    let handle = thread::spawn(move || {
        let mut buf = Vec::new();
        for _ in 0..3 {
            let r = server.receive(&mut buf).unwrap();
            let Req::Add(a, b) = decode(&buf).unwrap();
            server.reply(r, &encode(&Rep::Sum(a + b)).unwrap()).unwrap();
        }
    });
    let mut c = Client::open_in(&ns, "vigil/adder").unwrap();
    for (a, b) in [(1, 2), (-5, 5), (40, 2)] {
        let rep: Rep = c.call(&Req::Add(a, b)).unwrap();
        assert_eq!(rep, Rep::Sum(a + b));
    }
    handle.join().unwrap();
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
enum ServeRep {
    Sum(i32),
    Bad(String),
}

/// `Server::serve`: typed replies, and an undecodable request still gets a reply.
#[test]
fn serve_replies_to_every_request_also_an_undecodable_one() {
    let ns = temp_ns("serve");
    let mut server = Server::attach_in(&ns, "vigil/serve").unwrap();
    thread::spawn(move || server.serve(|Req::Add(a, b)| ServeRep::Sum(a + b), ServeRep::Bad));
    let mut c = Client::open_in(&ns, "vigil/serve").unwrap();
    assert_eq!(c.call::<_, ServeRep>(&Req::Add(20, 22)).unwrap(), ServeRep::Sum(42));
    let mut out = Vec::new();
    c.send(&[0xff; 3], &mut out).unwrap();
    assert!(matches!(decode::<ServeRep>(&out).unwrap(), ServeRep::Bad(m) if m.starts_with("bad request")));
    assert_eq!(c.call::<_, ServeRep>(&Req::Add(1, 1)).unwrap(), ServeRep::Sum(2), "the server keeps serving");
}

/// A server may hold receipts and reply later, in any order (QNX reply-driven model).
#[test]
fn deferred_replies_unblock_the_right_senders() {
    let ns = temp_ns("deferred");
    let mut server = Server::attach_in(&ns, "vigil/hold").unwrap();
    let ns2 = ns.clone();
    let clients: Vec<_> = (0..2)
        .map(|i| {
            let ns = ns2.clone();
            thread::spawn(move || {
                let mut c = Client::open_in(&ns, "vigil/hold").unwrap();
                let mut out = Vec::new();
                c.send(&[i as u8], &mut out).unwrap();
                (i, out)
            })
        })
        .collect();
    let mut buf = Vec::new();
    let mut held = Vec::new();
    for _ in 0..2 {
        let r = server.receive(&mut buf).unwrap();
        held.push((buf[0], r));
    }
    // Reply in reverse order of arrival; each sender gets its own answer.
    while let Some((who, r)) = held.pop() {
        server.reply(r, &[who + 100]).unwrap();
    }
    for h in clients {
        let (i, out) = h.join().unwrap();
        assert_eq!(out, vec![i as u8 + 100]);
    }
}

#[test]
fn second_server_on_same_name_is_refused() {
    let ns = temp_ns("dup");
    let _a = Server::attach_in(&ns, "vigil/one").unwrap();
    assert!(Server::attach_in(&ns, "vigil/one").is_err());
}

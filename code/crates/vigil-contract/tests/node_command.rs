//! The signed staff command, pinned (`cloud::node_command_vector`): the JSON
//! the gateway forwards, the bytes the cloud signs and the room node
//! verifies, and the Ed25519 signature by RFC 8032's TEST 1 key.

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use vigil_contract::node_command_vector as v;
use vigil_contract::*;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn key() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&unhex(v::SEED_HEX)).unwrap()
}

#[test]
fn the_vector_key_is_rfc_8032_test_1() {
    let public = key().public_key().as_ref().to_vec();
    assert_eq!(hex(&public), "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
    assert_eq!(B64.encode(&public), v::PUBLIC_KEY_B64);
}

#[test]
fn the_command_json_is_pinned_and_round_trips() {
    assert_eq!(serde_json::to_string(&v::body()).unwrap(), v::BODY_JSON);
    let back: NodeCommandBody = serde_json::from_str(v::BODY_JSON).unwrap();
    assert_eq!(back, v::body());
    // The nonce keeps its leading zeros on the wire.
    assert!(v::BODY_JSON.contains(r#""nonce":"00a1b2c3d4e5f607""#));
}

#[test]
fn the_signed_bytes_are_the_domain_then_postcard() {
    let bytes = node_command_signing_bytes(&v::body());
    assert!(bytes.starts_with(NODE_COMMAND_DOMAIN));
    assert_eq!(hex(&bytes), v::SIGNING_BYTES_HEX);
    // The node decodes what it verified: postcard round-trips the body.
    let back: NodeCommandBody = postcard::from_bytes(&bytes[NODE_COMMAND_DOMAIN.len()..]).unwrap();
    assert_eq!(back, v::body());
}

#[test]
fn the_signature_is_pinned_and_verifies_only_the_signed_bytes() {
    let bytes = node_command_signing_bytes(&v::body());
    let sig = key().sign(&bytes);
    assert_eq!(B64.encode(sig.as_ref()), v::SIG_B64);
    let public = UnparsedPublicKey::new(&ED25519, B64.decode(v::PUBLIC_KEY_B64).unwrap());
    assert!(public.verify(&bytes, &B64.decode(v::SIG_B64).unwrap()).is_ok());
    // Any other body (here: another target, an earlier claim, a replayed seq) fails.
    for changed in [
        NodeCommandBody { target: "VRN-D0002".into(), ..v::body() },
        NodeCommandBody { claim: 1, ..v::body() },
        NodeCommandBody { seq: 299, ..v::body() },
    ] {
        assert!(public.verify(&node_command_signing_bytes(&changed), sig.as_ref()).is_err());
    }
}

#[test]
fn command_ids_are_1_to_128_bytes_of_printable_ascii() {
    assert!(valid_command_id(&v::body().id));
    assert!(valid_command_id(&"x".repeat(MAX_COMMAND_ID_BYTES)));
    assert!(valid_command_id("~ !"));
    for bad in [String::new(), "x".repeat(MAX_COMMAND_ID_BYTES + 1), "tab\there".into(), "zoë".into(), "del\u{7f}".into()] {
        assert!(!valid_command_id(&bad), "{bad:?}");
    }
}

#[test]
fn an_uplink_ack_without_commands_still_reads() {
    let ack: UplinkAck = serde_json::from_str(r#"{"accepted":1,"duplicates":0}"#).unwrap();
    assert!(ack.commands.is_empty());
    let outcome: CommandOutcome = serde_json::from_str(r#"{"Rejected":{"reason":"command id"}}"#).unwrap();
    assert_eq!(outcome, CommandOutcome::Rejected { reason: "command id".into() });
}

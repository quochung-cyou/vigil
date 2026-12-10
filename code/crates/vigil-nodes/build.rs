//! The staff-command keys the room node accepts, from keys/cloud-command-keys.pub
//! (docs/CLOUD.md, "Command key"), as constants in the image. The build fails on an
//! empty list, a key that is not 32 bytes of base64url, or a duplicate: a node that
//! accepts no key, or a wrong one, must not be built.

use std::fmt::Write as _;

/// Base64url without padding (RFC 4648 section 5).
fn base64url(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a') as u32 + 26,
            b'0'..=b'9' => (c - b'0') as u32 + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        })
    };
    let bytes = s.as_bytes();
    if bytes.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut acc = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            acc |= val(c)? << (18 - 6 * i);
        }
        let n = chunk.len() * 6 / 8;
        for i in 0..n {
            out.push((acc >> (16 - 8 * i)) as u8);
        }
    }
    Some(out)
}

fn main() {
    let path = "keys/cloud-command-keys.pub";
    println!("cargo:rerun-if-changed={path}");
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut keys: Vec<[u8; 32]> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let field = line.split_whitespace().next().unwrap();
        let key: [u8; 32] = base64url(field)
            .and_then(|b| b.try_into().ok())
            .unwrap_or_else(|| panic!("{path}:{}: not a 32-byte Ed25519 public key in base64url: {field}", n + 1));
        if keys.contains(&key) {
            panic!("{path}:{}: the same key twice", n + 1);
        }
        keys.push(key);
    }
    if keys.is_empty() {
        panic!("{path}: no key; a room node that accepts no staff command must not be built");
    }
    let mut out = String::from("/// The staff-command signing keys (keys/cloud-command-keys.pub), checked by build.rs.\n");
    let _ = writeln!(out, "pub const COMMAND_KEYS: &[[u8; 32]] = &[");
    for k in &keys {
        let _ = writeln!(out, "    {k:?},");
    }
    out.push_str("];\n");
    let dest = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("command_keys.rs");
    std::fs::write(dest, out).unwrap();
}

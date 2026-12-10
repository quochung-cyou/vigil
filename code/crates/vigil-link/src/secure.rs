//! Authenticated, encrypted link to the gateway (docs/devices/SECURITY.md).
//!
//! The gateway's TCP port carries care data, so it is never plaintext off the
//! loopback interface. Protocol [D]: Noise IK (Noise Protocol Framework, rev
//! 34), `Noise_IK_25519_ChaChaPoly_BLAKE2s`:
//! - the host pins the gateway's static public key (written at
//!   commissioning, like an SSH host key), so it cannot be talked into a fake
//!   gateway;
//! - the gateway accepts a host only if the host's static public key is in
//!   its allow-list file, so a laptop on the care home's LAN cannot drive the
//!   nodes;
//! - one round trip, then every frame is encrypted and authenticated with
//!   ChaCha20-Poly1305 (a tampered or replayed record fails).
//!
//! Framing: Noise messages are at most 65,535 bytes, so each product frame
//! (wire.rs, up to 8 MiB) travels as records of u16 big-endian length +
//! ciphertext; the first record carries the frame length.

use crate::wire::MAX_FRAME;
use serde::{de::DeserializeOwned, Serialize};
use snow::{Builder, TransportState};
use std::io::{self, Read, Write};
use std::path::Path;

pub const PATTERN: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";
const MAX_NOISE: usize = 65_535;
const TAG: usize = 16;
const CHUNK: usize = MAX_NOISE - TAG;

fn err(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

#[derive(Clone)]
pub struct Keypair {
    pub private: Vec<u8>,
    pub public: Vec<u8>,
}

pub fn generate_keypair() -> io::Result<Keypair> {
    let kp = Builder::new(PATTERN.parse().map_err(err)?).generate_keypair().map_err(err)?;
    Ok(Keypair { private: kp.private, public: kp.public })
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> io::Result<Vec<u8>> {
    let s = s.trim();
    if s.len() % 2 != 0 {
        return Err(err("odd-length hex"));
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(err)).collect()
}

/// Private key file: one line of hex (mode 0600). Public keys are derived, not stored.
pub fn load_private(path: &Path) -> io::Result<Vec<u8>> {
    let k = unhex(&std::fs::read_to_string(path)?)?;
    if k.len() != 32 {
        return Err(err(format!("{}: expected a 32-byte key", path.display())));
    }
    Ok(k)
}

/// Allow-list file: one hex public key per line, `#` comments.
pub fn load_allow_list(path: &Path) -> io::Result<Vec<Vec<u8>>> {
    parse_allow_list(&std::fs::read_to_string(path)?).map_err(|e| err(format!("{}: {e}", path.display())))
}

/// An allow-list's text: every key 32 bytes of hex, and at least one key (a
/// gateway that allows no host would serve no one).
pub fn parse_allow_list(text: &str) -> Result<Vec<Vec<u8>>, String> {
    let mut keys = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let key = unhex(line).map_err(|e| format!("line {}: {e}", n + 1))?;
        if key.len() != 32 {
            return Err(format!("line {}: a key is 32 bytes, got {}", n + 1, key.len()));
        }
        keys.push(key);
    }
    if keys.is_empty() {
        return Err("the allow-list names no host key".into());
    }
    Ok(keys)
}

fn write_msg(w: &mut impl Write, m: &[u8]) -> io::Result<()> {
    w.write_all(&(m.len() as u16).to_be_bytes())?;
    w.write_all(m)
}

fn read_msg(r: &mut impl Read, buf: &mut Vec<u8>) -> io::Result<()> {
    let mut len = [0u8; 2];
    r.read_exact(&mut len)?;
    buf.resize(u16::from_be_bytes(len) as usize, 0);
    r.read_exact(buf)
}

pub struct SecureStream<S> {
    stream: S,
    noise: TransportState,
    /// The other side's static public key (authenticated by the handshake).
    pub remote_static: Vec<u8>,
    buf: Vec<u8>,
    plain: Vec<u8>,
}

impl<S: Read + Write> SecureStream<S> {
    /// Host side: connect to a gateway whose static public key is `gateway_public`.
    pub fn initiate(mut stream: S, local_private: &[u8], gateway_public: &[u8]) -> io::Result<Self> {
        let mut hs = Builder::new(PATTERN.parse().map_err(err)?)
            .local_private_key(local_private)
            .remote_public_key(gateway_public)
            .build_initiator()
            .map_err(err)?;
        let mut out = vec![0u8; MAX_NOISE];
        let n = hs.write_message(&[], &mut out).map_err(err)?;
        write_msg(&mut stream, &out[..n])?;
        stream.flush()?;
        let mut msg = Vec::new();
        read_msg(&mut stream, &mut msg)?;
        let mut payload = vec![0u8; MAX_NOISE];
        hs.read_message(&msg, &mut payload).map_err(|e| err(format!("gateway handshake failed (wrong gateway key?): {e}")))?;
        let remote_static = gateway_public.to_vec();
        let noise = hs.into_transport_mode().map_err(err)?;
        Ok(SecureStream { stream, noise, remote_static, buf: vec![0u8; MAX_NOISE], plain: vec![0u8; MAX_NOISE] })
    }

    /// Gateway side: accept a host whose static key is in `allowed`.
    pub fn respond(mut stream: S, local_private: &[u8], allowed: &[Vec<u8>]) -> io::Result<Self> {
        let mut hs = Builder::new(PATTERN.parse().map_err(err)?).local_private_key(local_private).build_responder().map_err(err)?;
        let mut msg = Vec::new();
        read_msg(&mut stream, &mut msg)?;
        let mut payload = vec![0u8; MAX_NOISE];
        hs.read_message(&msg, &mut payload).map_err(|e| err(format!("host handshake failed: {e}")))?;
        let remote_static = hs.get_remote_static().ok_or_else(|| err("no host key"))?.to_vec();
        if !allowed.iter().any(|k| k == &remote_static) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("host key {} is not allowed", hex(&remote_static))));
        }
        let mut out = vec![0u8; MAX_NOISE];
        let n = hs.write_message(&[], &mut out).map_err(err)?;
        write_msg(&mut stream, &out[..n])?;
        stream.flush()?;
        let noise = hs.into_transport_mode().map_err(err)?;
        Ok(SecureStream { stream, noise, remote_static, buf: vec![0u8; MAX_NOISE], plain: vec![0u8; MAX_NOISE] })
    }

    fn send_record(&mut self, plain: &[u8]) -> io::Result<()> {
        let n = self.noise.write_message(plain, &mut self.buf).map_err(err)?;
        let SecureStream { stream, buf, .. } = self;
        write_msg(stream, &buf[..n])
    }

    fn recv_record(&mut self) -> io::Result<usize> {
        let mut msg = Vec::new();
        read_msg(&mut self.stream, &mut msg)?;
        self.noise.read_message(&msg, &mut self.plain).map_err(|e| err(format!("record failed authentication: {e}")))
    }

    /// One frame of opaque bytes (a length record, then the body in records).
    pub fn write_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() > MAX_FRAME {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "frame too large"));
        }
        self.send_record(&(bytes.len() as u32).to_le_bytes())?;
        for chunk in bytes.chunks(CHUNK) {
            self.send_record(chunk)?;
        }
        self.stream.flush()
    }

    /// A value as postcard (the host link's messages).
    pub fn write_frame<T: Serialize>(&mut self, v: &T) -> io::Result<()> {
        let bytes = postcard::to_allocvec(v).map_err(err)?;
        self.write_bytes(&bytes)
    }

    /// A value as JSON: for types postcard cannot carry, such as the contract's
    /// internally tagged `UplinkBody` (the site link's messages).
    pub fn write_json<T: Serialize>(&mut self, v: &T) -> io::Result<()> {
        let bytes = serde_json::to_vec(v).map_err(err)?;
        self.write_bytes(&bytes)
    }

    pub fn read_frame<T: DeserializeOwned>(&mut self) -> io::Result<T> {
        let body = self.read_bytes()?;
        postcard::from_bytes(&body).map_err(err)
    }

    pub fn read_json<T: DeserializeOwned>(&mut self) -> io::Result<T> {
        let body = self.read_bytes()?;
        serde_json::from_slice(&body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    pub fn read_bytes(&mut self) -> io::Result<Vec<u8>> {
        let n = self.recv_record()?;
        if n != 4 {
            return Err(err("bad frame header record"));
        }
        let len = u32::from_le_bytes(self.plain[..4].try_into().unwrap()) as usize;
        if len > MAX_FRAME {
            return Err(err(format!("frame of {len} bytes")));
        }
        let mut body = Vec::with_capacity(len);
        while body.len() < len {
            let n = self.recv_record()?;
            body.extend_from_slice(&self.plain[..n]);
        }
        if body.len() != len {
            return Err(err("frame longer than announced"));
        }
        Ok(body)
    }

    pub fn get_ref(&self) -> &S {
        &self.stream
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn mutual_authentication_and_large_frames() {
        let gw = generate_keypair().unwrap();
        let host = generate_keypair().unwrap();
        let stranger = generate_keypair().unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let gw_priv = gw.private.clone();
        let allowed = vec![host.public.clone()];
        let server = std::thread::spawn(move || {
            // First connection: the allowed host. Second: a stranger, refused.
            let (s, _) = l.accept().unwrap();
            let mut ss = SecureStream::respond(s, &gw_priv, &allowed).unwrap();
            let big: Vec<u8> = ss.read_frame().unwrap();
            ss.write_frame(&(big.len() as u64, big.iter().map(|b| *b as u64).sum::<u64>())).unwrap();
            let (s2, _) = l.accept().unwrap();
            let r = SecureStream::respond(s2, &gw_priv, &allowed);
            assert_eq!(r.err().unwrap().kind(), io::ErrorKind::PermissionDenied);
        });
        let mut c = SecureStream::initiate(TcpStream::connect(addr).unwrap(), &host.private, &gw.public).unwrap();
        let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        c.write_frame(&big).unwrap();
        let (n, sum): (u64, u64) = c.read_frame().unwrap();
        assert_eq!(n, big.len() as u64);
        assert_eq!(sum, big.iter().map(|b| *b as u64).sum::<u64>());
        // The stranger completes its half of the handshake but the gateway hangs up on it.
        let s = TcpStream::connect(addr).unwrap();
        let r = SecureStream::initiate(s, &stranger.private, &gw.public);
        assert!(r.is_err(), "a host not on the allow-list gets no session");
        server.join().unwrap();
    }

    #[test]
    fn a_fake_gateway_is_detected_by_the_pinned_key() {
        let real = generate_keypair().unwrap();
        let fake = generate_keypair().unwrap();
        let host = generate_keypair().unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let fake_priv = fake.private.clone();
        let host_pub = host.public.clone();
        std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let _ = SecureStream::respond(s, &fake_priv, &[host_pub]);
        });
        let r = SecureStream::initiate(TcpStream::connect(addr).unwrap(), &host.private, &real.public);
        assert!(r.is_err());
    }

    #[test]
    fn allow_lists_hold_at_least_one_32_byte_key() {
        let (k1, k2) = ("11".repeat(32), "22".repeat(32));
        let ok = parse_allow_list(&format!("# hosts\n{k1}\n\n{k2}  # the HIL's driver\n")).unwrap();
        assert_eq!(ok, vec![vec![0x11; 32], vec![0x22; 32]]);
        assert_eq!(parse_allow_list("").unwrap_err(), "the allow-list names no host key");
        assert_eq!(parse_allow_list("# nobody yet\n\n").unwrap_err(), "the allow-list names no host key");
        assert_eq!(parse_allow_list(&format!("{k1}\n{}\n", "33".repeat(31))).unwrap_err(), "line 2: a key is 32 bytes, got 31");
        assert!(parse_allow_list(&"44".repeat(33)).unwrap_err().contains("got 33"));
        assert!(parse_allow_list(&format!("{k1}\nzz{}\n", "55".repeat(31))).unwrap_err().starts_with("line 2:"), "not hex");
        // The file loader refuses the same, naming the file.
        let dir = std::env::temp_dir().join(format!("vigil-link-allow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (good, empty) = (dir.join("allow"), dir.join("empty"));
        std::fs::write(&good, format!("{k1}\n")).unwrap();
        std::fs::write(&empty, "# none\n").unwrap();
        assert_eq!(load_allow_list(&good).unwrap(), vec![vec![0x11; 32]]);
        let e = load_allow_list(&empty).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
        assert!(e.to_string().contains("empty: the allow-list names no host key"), "{e}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

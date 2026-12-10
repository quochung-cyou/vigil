//! Record ids, pseudonyms and secrets.
//!
//! Record ids and pseudonyms are random in service. An export draws them
//! from a seeded generator instead, so exporting the same inputs twice
//! writes the same bytes (its `--check` relies on it). Secrets (session
//! tokens, device credentials, factory secrets, claim codes) always come
//! from the operating system's generator.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::rngs::OsRng;
use rand::{Rng, RngCore, SeedableRng};
use rand_chacha::ChaCha20Rng;
use sha2::{Digest, Sha256};
use std::sync::Mutex;
use uuid::Uuid;

pub enum Ids {
    Random,
    Seeded(Mutex<ChaCha20Rng>),
}

/// Crockford base32 (no I, L, O, U): unambiguous when read aloud or typed.
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

impl Ids {
    pub fn seeded(seed: u64) -> Self {
        Ids::Seeded(Mutex::new(ChaCha20Rng::seed_from_u64(seed)))
    }

    fn bytes<const N: usize>(&self) -> [u8; N] {
        let mut b = [0u8; N];
        match self {
            Ids::Random => OsRng.fill_bytes(&mut b),
            Ids::Seeded(rng) => rng.lock().expect("ids lock").fill_bytes(&mut b),
        }
        b
    }

    /// A version-4 UUID.
    pub fn uuid(&self) -> Uuid {
        uuid::Builder::from_random_bytes(self.bytes::<16>()).into_uuid()
    }

    /// A resident pseudonym, "R-" + 8 Crockford base32 characters (40 bits).
    pub fn pseudonym(&self) -> String {
        let b = self.bytes::<5>();
        let mut v = u64::from_be_bytes([0, 0, 0, b[0], b[1], b[2], b[3], b[4]]);
        let mut out = [0u8; 8];
        for c in out.iter_mut().rev() {
            *c = CROCKFORD[(v & 31) as usize];
            v >>= 5;
        }
        format!("R-{}", std::str::from_utf8(&out).expect("ascii"))
    }
}

/// 256 random bits, base64url: session tokens, device credentials, factory secrets.
pub fn secret_token() -> String {
    let mut b = [0u8; 32];
    OsRng.fill_bytes(&mut b);
    URL_SAFE_NO_PAD.encode(b)
}

/// A claim code as printed on a device label: 4 groups of 4 Crockford
/// base32 characters (80 bits).
pub fn claim_code() -> String {
    let mut rng = OsRng;
    let groups: Vec<String> = (0..4)
        .map(|_| (0..4).map(|_| CROCKFORD[rng.gen_range(0..32)] as char).collect())
        .collect();
    groups.join("-")
}

/// Normalise a typed claim code: upper case, no spaces, and the Crockford
/// read-alikes (I, L → 1; O → 0).
pub fn normalise_claim_code(code: &str) -> String {
    code.trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            'I' | 'L' => '1',
            'O' => '0',
            other => other,
        })
        .collect()
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(sha256(data))
}

/// Constant-time equality for secret digests.
pub fn digest_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_ids_repeat_and_random_ids_differ() {
        let a = Ids::seeded(7);
        let b = Ids::seeded(7);
        assert_eq!(a.uuid(), b.uuid());
        assert_eq!(a.pseudonym(), b.pseudonym());
        assert_ne!(Ids::Random.uuid(), Ids::Random.uuid());
        assert_eq!(a.uuid().get_version_num(), 4);
    }

    #[test]
    fn pseudonyms_and_claim_codes_use_crockford() {
        let p = Ids::seeded(1).pseudonym();
        assert!(p.starts_with("R-") && p.len() == 10, "{p}");
        assert!(p[2..].bytes().all(|c| CROCKFORD.contains(&c)));
        let code = claim_code();
        assert_eq!(code.len(), 19);
        assert_eq!(normalise_claim_code(&code.to_lowercase()), code);
        assert_eq!(normalise_claim_code(" ab1o-ilxx "), "AB10-11XX");
        assert!(code.bytes().filter(|&c| c != b'-').all(|c| CROCKFORD.contains(&c)));
    }

    #[test]
    fn digests_compare_in_constant_time() {
        let x = sha256(b"a");
        assert!(digest_eq(&x, &sha256(b"a")));
        assert!(!digest_eq(&x, &sha256(b"b")));
        assert!(!digest_eq(&x, &x[..31]));
        assert_eq!(secret_token().len(), 43);
    }
}

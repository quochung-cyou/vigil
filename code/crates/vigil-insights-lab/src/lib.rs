//! The simulation side of vigil-insights: replay recorded product outputs
//! through the room node's insights ([`episode`]), score nights against the
//! simulator's truth ([`nights`], [`truth`]), fit the sleep model on
//! validation nights ([`fit`]), after checking that movement separates
//! sleep from wake on them ([`movement`]). The product crate never sees the truth.

pub mod episode;
pub mod fit;
pub mod movement;
pub mod nights;
pub mod truth;

use sha2::{Digest, Sha256};
use vigil_contract::InputDigest;

pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Read a file and its digest (for an output's provenance).
/// A JSON input's bytes, plain or gzip (vigil_contract's one fixture
/// reader), and the sha256 of its JSON: the digest `fixtures/manifest.json`
/// and the recordings manifest record, the same for both copies of a file.
pub fn read_with_digest(path: &std::path::Path) -> Result<(Vec<u8>, InputDigest), String> {
    let bytes = vigil_contract::fixtures::read_json_bytes(path).map_err(|e| e.to_string())?;
    let d = InputDigest { name: path.display().to_string(), sha256: sha256_hex(&bytes) };
    Ok((bytes, d))
}

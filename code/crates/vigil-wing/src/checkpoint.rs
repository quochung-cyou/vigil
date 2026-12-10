//! A home run's checkpoint: everything the run has become at a physics step,
//! so that a run built again from the same configuration ("construct, then
//! restore": `WingSim::new` makes the plans, layout, cameras, models, maps and
//! every node's provisioning) continues exactly as the uninterrupted run
//! would. The equivalence test (tests/checkpoint_resume.rs) holds a resumed
//! run's written files to the uninterrupted run's, byte for byte.
//!
//! What is carried: the run's clock (its physics step), every resident, every
//! apartment's World (vigil-world `WorldState`, the product nodes' own state
//! inside it, vigil-nodes `LocalBus::export_state`), its doors, the staff, the
//! scoring references, and what the home recorded so far. The product
//! crates' state export is behind their `sim-checkpoint` feature, which only
//! the simulator turns on: no product build has it (gate check DEP-02
//! feature-firewall), and no wire message carries it.
//!
//! The bytes: `MAGIC` (16 bytes), the format version (u32, little endian),
//! the body's length (u64, little endian) and its sha256 (32 bytes), then the
//! body, postcard (exact for every f32 and f64, infinities included). A
//! checkpoint whose magic, version, length or hash is wrong is refused with
//! the cause named, before anything is restored.

use crate::door::{BathDoor, PassDoorState};
use crate::resident::WingResidentState;
use crate::scoring::Reference;
use crate::sim::WingSim;
use crate::staff::StaffTeam;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vigil_contract::{WingFrame, WingStaffCommand};
use vigil_world::world::WorldState;

/// The first 16 bytes of every checkpoint.
pub const MAGIC: [u8; 16] = *b"vigil-wing-ckpt\0";
/// The body's layout. A change to what is carried, or to its order, is a new version.
/// - 1: the layout of the first checkpoint (05041db3, A1a).
/// - 2: vigil-perception `PerceiverState` carries K1's walker track (`walker_rest`, D-30's
///   rule 2). Six fields were added to it between 1 and 2 without a new version, a defect
///   from before 2: `walker_join_memo`, `companion`, `held_since_seen`, `joint_runs`,
///   `identity_rule` and `guard`. A version-1 checkpoint is refused by its version.
/// - 3: the staff carry #254's kneel beside a resident on the floor. Each call
///   (`staff::Call`) has its kneel records (`kneels`) and `seen_down_t`, `down_seen`,
///   `at_kneel` and `room_made`, and a carer's phase has `ToKneel` and `StandingAside`,
///   ahead of `Escorting`: postcard numbers an enum's variants in order, so a version-2
///   body would read each later phase as another. A version-2 checkpoint is refused by
///   its version.
pub const FORMAT_VERSION: u32 = 3;
const HEADER_BYTES: usize = 16 + 4 + 8 + 32;

/// Why a checkpoint's bytes were refused.
#[derive(Clone, Debug, PartialEq)]
pub enum CheckpointError {
    /// Fewer bytes than the header.
    Truncated { bytes: usize },
    /// The first 16 bytes are not `MAGIC`: not a checkpoint.
    NotACheckpoint,
    /// Written by another format version than this binary reads.
    Version { found: u32, reads: u32 },
    /// The body is not as long as the header says.
    Length { header: u64, body: usize },
    /// The body's sha256 is not the header's: the bytes changed.
    Hash { header: String, body: String },
    /// The body does not decode, or does not fit this run.
    Body(String),
}

impl std::fmt::Display for CheckpointError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CheckpointError::Truncated { bytes } => write!(f, "checkpoint: truncated, {bytes} bytes, shorter than its {HEADER_BYTES}-byte header"),
            CheckpointError::NotACheckpoint => write!(f, "checkpoint: not a vigil-wing checkpoint (wrong magic)"),
            CheckpointError::Version { found, reads } => write!(f, "checkpoint: format version {found}, this binary reads {reads}"),
            CheckpointError::Length { header, body } => write!(f, "checkpoint: the header says {header} body bytes, there are {body}"),
            CheckpointError::Hash { header, body } => write!(f, "checkpoint: the body's sha256 is {body}, the header's {header}"),
            CheckpointError::Body(e) => write!(f, "checkpoint: {e}"),
        }
    }
}

impl std::error::Error for CheckpointError {}

/// An apartment: its World and its two doors.
#[derive(Serialize, Deserialize)]
pub(crate) struct AptState {
    pub(crate) world: WorldState,
    pub(crate) bath_door: BathDoor,
    pub(crate) entry_door: PassDoorState,
}

/// Everything the run has become (see the module).
#[derive(Serialize, Deserialize)]
pub(crate) struct WingSimState {
    pub(crate) tick: u64,
    pub(crate) residents: Vec<WingResidentState>,
    pub(crate) apts: Vec<AptState>,
    pub(crate) team: StaffTeam,
    pub(crate) references: Vec<Reference>,
    pub(crate) inside: Vec<Vec<(f32, bool)>>,
    // Contract types, which leave fields out by default: into the checkpoint as JSON.
    #[serde(with = "vigil_contract::checkpoint_json")]
    pub(crate) frames: Vec<WingFrame>,
    #[serde(with = "vigil_contract::checkpoint_json")]
    pub(crate) staff_commands: Vec<WingStaffCommand>,
    pub(crate) corridor_doors: Vec<PassDoorState>,
}

/// The body of checkpoint `bytes`, its header checked.
pub fn body(bytes: &[u8]) -> Result<&[u8], CheckpointError> {
    if bytes.len() < HEADER_BYTES {
        return Err(CheckpointError::Truncated { bytes: bytes.len() });
    }
    if bytes[..16] != MAGIC {
        return Err(CheckpointError::NotACheckpoint);
    }
    let version = u32::from_le_bytes(bytes[16..20].try_into().expect("4 bytes"));
    if version != FORMAT_VERSION {
        return Err(CheckpointError::Version { found: version, reads: FORMAT_VERSION });
    }
    let length = u64::from_le_bytes(bytes[20..28].try_into().expect("8 bytes"));
    let body = &bytes[HEADER_BYTES..];
    if length != body.len() as u64 {
        return Err(CheckpointError::Length { header: length, body: body.len() });
    }
    let hash = Sha256::digest(body);
    if hash[..] != bytes[28..60] {
        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        return Err(CheckpointError::Hash { header: hex(&bytes[28..60]), body: hex(&hash) });
    }
    Ok(body)
}

/// `body` behind its header.
fn framed(body: Vec<u8>) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_BYTES + body.len());
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&(body.len() as u64).to_le_bytes());
    out.extend_from_slice(&Sha256::digest(&body));
    out.extend_from_slice(&body);
    out
}

impl WingSim {
    /// The run at its current step, as checkpoint bytes. `&mut`: an
    /// apartment's pendant events are read and queued again, and each
    /// product bus is reached in place. Refused for a run whose product runs
    /// in other processes (only `LocalBus` nodes export their state), and
    /// for a state holding a value the bytes cannot carry, named by its path
    /// (vigil-contract `checkpoint_json::check`: postcard's own error names
    /// nothing).
    pub fn snapshot(&mut self) -> Result<Vec<u8>, String> {
        let state = self.export_state()?;
        vigil_contract::checkpoint_json::check(&state)?;
        let body = postcard::to_allocvec(&state).map_err(|e| format!("checkpoint: encode: {e}"))?;
        Ok(framed(body))
    }

    /// Per apartment, which of the states a checkpoint carries are live now
    /// (vigil-world `Liveness`): what the equivalence test checks at each of
    /// its snapshot points. Reads the state only.
    pub fn liveness(&mut self) -> Result<Vec<vigil_world::world::Liveness>, String> {
        self.apts.iter_mut().map(|a| a.world.liveness()).collect()
    }

    /// Continue from checkpoint `bytes`. The run must be built from the
    /// same configuration and not yet started (step 0): what the checkpoint
    /// does not carry is what construction makes. A checkpoint refused on its
    /// header, its hash or its decoding restores nothing.
    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), CheckpointError> {
        if self.tick() != 0 {
            return Err(CheckpointError::Body(format!("this run is at step {}, a checkpoint restores a run not yet started", self.tick())));
        }
        let state: WingSimState = postcard::from_bytes(body(bytes)?).map_err(|e| CheckpointError::Body(format!("decode: {e}")))?;
        self.import_state(state).map_err(CheckpointError::Body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_framed_body_reads_back_and_every_damage_is_named() {
        let bytes = framed(b"the body".to_vec());
        assert_eq!(body(&bytes).unwrap(), b"the body");
        assert_eq!(body(&bytes[..10]), Err(CheckpointError::Truncated { bytes: 10 }));
        let mut foreign = bytes.clone();
        foreign[0] ^= 1;
        assert_eq!(body(&foreign), Err(CheckpointError::NotACheckpoint));
        let mut future = bytes.clone();
        future[16..20].copy_from_slice(&(FORMAT_VERSION + 1).to_le_bytes());
        assert_eq!(body(&future), Err(CheckpointError::Version { found: FORMAT_VERSION + 1, reads: FORMAT_VERSION }));
        assert!(matches!(body(&bytes[..bytes.len() - 1]), Err(CheckpointError::Length { header: 8, body: 7 })));
        let mut flipped = bytes.clone();
        *flipped.last_mut().unwrap() ^= 0x10;
        assert!(matches!(body(&flipped), Err(CheckpointError::Hash { .. })));
        for e in [body(&foreign).unwrap_err(), body(&future).unwrap_err(), body(&flipped).unwrap_err()] {
            assert!(e.to_string().starts_with("checkpoint: "), "{e}");
        }
    }

    /// A version-1 checkpoint, whose body lacks K1's walker track (D-30's rule 2), is
    /// refused by its version before its body is read (the engineering review's readings of
    /// rule 2, sha256 16bcf11c, K1.7). Version 2 carried it.
    #[test]
    fn a_version_1_checkpoint_is_refused_by_its_version() {
        let mut old = framed(b"a version-1 body".to_vec());
        old[16..20].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(body(&old), Err(CheckpointError::Version { found: 1, reads: FORMAT_VERSION }));
        assert_eq!(body(&old).unwrap_err().to_string(), format!("checkpoint: format version 1, this binary reads {FORMAT_VERSION}"));
    }

    /// The format is version 3 (#254: the calls' kneel records and the carer's two phases
    /// beside a resident on the floor), and a version-2 checkpoint, whose body lacks them,
    /// is refused by its version before its body is read.
    #[test]
    fn a_version_2_checkpoint_is_refused_by_its_version() {
        assert_eq!(FORMAT_VERSION, 3, "#254's kneel records are a new version");
        let mut old = framed(b"a version-2 body".to_vec());
        old[16..20].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(body(&old), Err(CheckpointError::Version { found: 2, reads: 3 }));
        assert_eq!(body(&old).unwrap_err().to_string(), "checkpoint: format version 2, this binary reads 3");
    }
}

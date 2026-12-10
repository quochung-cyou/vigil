//! Whether a split of recordings is out of sample: no held-out (test) frame
//! may be one of the fitted (training) frames. Nights recorded from the same
//! seeded scenario come out frame-identical until something (an errand) makes
//! them differ, whatever their files' hashes or lengths: a 300 s night is a
//! prefix of a 600 s one. So the check is per frame: the same apartment and
//! the same frame content (its JSON, the time included), whatever the two
//! nights' World seeds. A World's seed seeds its sensors' noise (vigil-world
//! `World::with_bus`), and no frame carries it: a scenario recorded again
//! under another seed is the same world, frame for frame, until the noise
//! changes what happens (ledger N-60). For every lab's fit/held-out or
//! train/test split (vigil-world `place_bounds`, the perception and vitals
//! labs). Scoring and development only.
//!
//! A frame's content is compared by a 64-bit FNV-1a hash of its JSON: two
//! identical frames always match, and two different ones match only on a hash
//! collision, which can refuse a valid split but never pass a leaking one.

use crate::Recording;
use serde::Serialize;
use std::collections::HashSet;

/// One recording's frames as comparable keys.
#[derive(Clone, Debug)]
pub struct FrameKeys {
    /// The apartment number (None: not an apartment of a home run).
    pub apartment: Option<u32>,
    /// The apartment World's seed (`ApartmentRef::world_seed`; None: not
    /// stated). Stated, never compared: no frame carries it.
    pub seed: Option<u64>,
    pub frames: usize,
    keys: HashSet<u64>,
}

/// FNV-1a, 64 bit, of `bytes`.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))
}

impl FrameKeys {
    /// `rec`'s frames, apartment and seed.
    pub fn of(rec: &Recording) -> Self {
        let apt = rec.meta.apartment.as_ref();
        Self::from_frames(apt.map(|a| a.number), apt.and_then(|a| a.world_seed), &rec.frames)
    }

    /// Any serializable frames, for an apartment and a seed.
    pub fn from_frames<T: Serialize>(apartment: Option<u32>, seed: Option<u64>, frames: &[T]) -> Self {
        let keys = frames.iter().map(|f| fnv1a(&serde_json::to_vec(f).expect("a frame serializes"))).collect();
        FrameKeys { apartment, seed, frames: frames.len(), keys }
    }
}

/// How many of `held`'s frames are among `fit`'s: the same apartment and the
/// same content, whatever the two World seeds. 0: out of sample against it.
pub fn shared_frames(fit: &FrameKeys, held: &FrameKeys) -> usize {
    if fit.apartment != held.apartment {
        return 0;
    }
    held.keys.intersection(&fit.keys).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 300 s night that is the prefix of a fitted 600 s one shares all its
    /// frames; one that diverged after 100 s shares 100; another apartment
    /// shares none. The seed is never compared: the same frames under another
    /// seed, or none stated, are shared, and other frames under the same seed
    /// are not.
    #[test]
    fn a_held_out_prefix_of_a_fitted_night_shares_its_frames() {
        let night = |world: u64, n: u32| (0..n).map(|t| (t, world)).collect::<Vec<_>>();
        let fit = FrameKeys::from_frames(Some(2), Some(31), &night(31, 600));
        let prefix = FrameKeys::from_frames(Some(2), Some(31), &night(31, 300));
        assert_eq!(shared_frames(&fit, &prefix), 300);
        let mut diverged = night(31, 100);
        diverged.extend((100..300).map(|t| (t, 99)));
        assert_eq!(shared_frames(&fit, &FrameKeys::from_frames(Some(2), Some(31), &diverged)), 100);
        assert_eq!(shared_frames(&fit, &FrameKeys::from_frames(Some(3), Some(31), &night(31, 300))), 0);
        assert_eq!(shared_frames(&fit, &FrameKeys::from_frames(Some(2), Some(2031), &night(31, 300))), 300);
        assert_eq!(shared_frames(&fit, &FrameKeys::from_frames(Some(2), None, &night(31, 300))), 300);
        assert_eq!(shared_frames(&fit, &FrameKeys::from_frames(Some(2), Some(31), &night(2031, 300))), 0);
    }

    /// A night recorded again under another World seed is the same world,
    /// frame for frame, so it is never out of sample against the first (ledger
    /// N-60: the routine windows' apt-7 repeated the fitted scripted night's
    /// apt-7 under seeds 5071 and 6071 against 71). On the committed showcase
    /// recording, stated under two seeds.
    #[test]
    fn the_same_world_under_another_seed_shares_every_frame() {
        let path = crate::fixtures::path(env!("CARGO_MANIFEST_DIR"), crate::fixtures::APARTMENT_NIGHT);
        let bytes = crate::fixtures::read_json_bytes(&path).unwrap_or_else(|e| panic!("{e}"));
        let mut fit: Recording = serde_json::from_slice(&bytes).expect("the fixture is a recording");
        let mut held = fit.clone();
        fit.meta.apartment.as_mut().expect("an apartment's recording").world_seed = Some(11);
        held.meta.apartment.as_mut().expect("an apartment's recording").world_seed = Some(5011);
        let (fit, held) = (FrameKeys::of(&fit), FrameKeys::of(&held));
        assert!(held.frames > 0, "the fixture has frames");
        assert_eq!(shared_frames(&fit, &held), held.frames);
    }
}

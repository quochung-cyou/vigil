//! Where a ChaCha8 stream stands, for the simulator's checkpoint: its seed,
//! stream and word position (rand_chacha's own accessors). A generator made
//! from it continues with exactly the numbers the original would have drawn
//! next.

use rand_chacha::rand_core::SeedableRng;
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RngState {
    seed: [u8; 32],
    stream: u64,
    word_pos: u128,
}

impl RngState {
    pub fn of(rng: &ChaCha8Rng) -> Self {
        RngState { seed: rng.get_seed(), stream: rng.get_stream(), word_pos: rng.get_word_pos() }
    }

    /// A generator at this position.
    pub fn rng(&self) -> ChaCha8Rng {
        let mut rng = ChaCha8Rng::from_seed(self.seed);
        rng.set_stream(self.stream);
        rng.set_word_pos(self.word_pos);
        rng
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::Rng;

    #[test]
    fn a_restored_stream_draws_what_the_original_draws_next() {
        let mut a = ChaCha8Rng::seed_from_u64(42);
        a.set_stream(7);
        for _ in 0..13 {
            let _: u32 = a.gen();
        }
        let _: f64 = a.gen();
        let mut b = RngState::of(&a).rng();
        let next_a: Vec<u64> = (0..100).map(|_| a.gen()).collect();
        let next_b: Vec<u64> = (0..100).map(|_| b.gen()).collect();
        assert_eq!(next_a, next_b);
    }

    /// A real stream's state (its word position a u128) passes the
    /// checkpoint's walk (vigil-contract checkpoint_json::check, which once
    /// refused every u128) and goes through postcard and back the same.
    #[test]
    fn a_stream_state_passes_the_checkpoint_walk_and_its_encoding() {
        let mut rng = ChaCha8Rng::seed_from_u64(7);
        rng.set_stream(3);
        rng.set_word_pos(u128::from(u64::MAX) * 16 + 5);
        let _: u64 = rng.gen();
        let state = RngState::of(&rng);
        assert!(state.word_pos > u128::from(u64::MAX), "a word position past 64 bits");
        assert_eq!(vigil_contract::checkpoint_json::check(&state), Ok(()));
        let bytes = postcard::to_allocvec(&state).unwrap();
        let back: RngState = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(back, state);
        assert_eq!(postcard::to_allocvec(&back).unwrap(), bytes);
        assert_eq!(back.rng().gen::<u64>(), rng.gen::<u64>(), "the decoded state draws the original's next number");
    }
}

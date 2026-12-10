//! The perception lab's arrangements, digested so two commits' arrangements
//! can be compared line by line: the seeded scatter and jitter draws and the
//! two fixed held-out arrangements. For any row that changes a layout rule
//! the lab's checks use (`sampler::arrangement_faults`).
//!
//! Run, from `code/` (ignored: a measurement, not a check):
//!   cargo test --offline --release -p vigil-perception-lab --test seeded_arrangement_digests -- --ignored --nocapture
//! and keep the `ARR` lines; compare two commits' lines with `diff`.
//!
//! What is drawn: the lab's own base, `stage::Lab::world()` (its `layout`,
//! and `stage.room` for the camera room's polygon), as every dataset and
//! episode set draws on it. Then:
//! - `held-out-v1` and `held-out-v2`: `sampler::held_out_layout` and
//!   `held_out_layout_v2` of that base, one line each, seed `-`. Where the
//!   layouts' checks refuse one, the refusal text stands in for the digest.
//! - `scatter` and `jitter`: seeds 0..1000, one ChaCha8Rng per seed,
//!   scatter then jitter from the same rng, as
//!   `sampler::tests::every_lab_arrangement_passes_the_layouts_own_checks`.
//!
//! Each line: `ARR <kind> <seed|-> <sha256 of the layout's JSON | REFUSED:
//! text> drawn <n> refused <n> kept <n> <the furniture as JSON>` (draw counts
//! 0 for the held-out arrangements, which draw nothing).
//!
//! Self-check: every seed is drawn twice from a fresh rng, and the two must
//! serialize identically, or a comparison would mean nothing.

use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use sha2::{Digest, Sha256};
use vigil_contract::Layout;
use vigil_perception_lab::sampler::{held_out_layout, held_out_layout_v2, jitter_layout, scatter_layout, Draws};
use vigil_perception_lab::stage::Lab;

fn json(l: &Layout) -> String {
    serde_json::to_string(l).expect("a layout serializes")
}

fn sha(s: &str) -> String {
    Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn line(kind: &str, seed: &str, l: &Layout, d: &Draws) -> String {
    let furniture = serde_json::to_string(&l.furniture).unwrap();
    format!("ARR {kind} {seed} {} drawn {} refused {} kept {} {furniture}", sha(&json(l)), d.drawn, d.refused, d.kept)
}

/// One seed's scatter and jitter arrangements and their draw counts.
fn draw(base: &Layout, room: &[[f32; 2]], seed: u64) -> [(Layout, Draws); 2] {
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let (mut s, mut j) = (Draws::default(), Draws::default());
    let a = scatter_layout(base, room, &mut rng, &mut s).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    let b = jitter_layout(base, room, &mut rng, &mut j).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    [(a, s), (b, j)]
}

#[test]
#[ignore]
fn seeded_arrangement_digests() {
    let lab = Lab::world().expect("the lab of the World's apartment");
    let (base, room) = (&lab.layout, &lab.stage.room);
    for (kind, held) in [("held-out-v1", held_out_layout(base)), ("held-out-v2", held_out_layout_v2(base))] {
        match held {
            Ok(l) => println!("{}", line(kind, "-", &l, &Draws::default())),
            Err(e) => println!("ARR {kind} - REFUSED: {e}"),
        }
    }
    for seed in 0..1000u64 {
        let first = draw(base, room, seed);
        let again = draw(base, room, seed);
        for (kind, ((l, d), (l2, _))) in ["scatter", "jitter"].into_iter().zip(first.iter().zip(again.iter())) {
            assert_eq!(json(l), json(l2), "{kind} seed {seed} is not reproducible");
            println!("{}", line(kind, &seed.to_string(), l, d));
        }
    }
}

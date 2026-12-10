//! The camera installation's variation, drawn once (vigil-world
//! `camera_node::Variation::draw`, from its named tolerance
//! `MOUNT_JITTER_M` and `AXIS_JITTER`), draws what `sampler::draw_scene`
//! and `episodes::finish` drew from their own literals before it was
//! named: the same values in the same order (mount x, y, z, then axis x,
//! y, z, then the LED scale, then the moon), bit for bit. Both now call it.

use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use vigil_world::camera_node::Variation;

/// One installation's draw as both call sites wrote it before the bounds
/// were named, their literals kept here only as the reference.
fn literal_draw(rng: &mut ChaCha8Rng) -> Variation {
    Variation {
        mount_offset: [rng.gen_range(-0.02..0.02), rng.gen_range(-0.02..0.02), rng.gen_range(-0.015..0.015)],
        axis_offset: [rng.gen_range(-0.02..0.02), rng.gen_range(-0.02..0.02), rng.gen_range(-0.02..0.02)],
        led_scale: rng.gen_range(0.8..1.2),
        moon: rng.gen_bool(0.6),
    }
}

fn bits(v: &Variation) -> ([u64; 3], [u64; 3], u64, bool) {
    (v.mount_offset.map(f64::to_bits), v.axis_offset.map(f64::to_bits), v.led_scale.to_bits(), v.moon)
}

/// 300 draws from each of four fixed seeds, one rng per seed for each
/// form: every `Variation::draw` bit-identical to the literal draw.
#[test]
fn the_named_installation_tolerance_draws_what_the_literals_drew() {
    for seed in [0u64, 1, 7700, 9000] {
        let (mut old, mut new) = (ChaCha8Rng::seed_from_u64(seed), ChaCha8Rng::seed_from_u64(seed));
        for k in 0..300 {
            let (a, b) = (literal_draw(&mut old), Variation::draw(&mut new));
            assert_eq!(bits(&a), bits(&b), "seed {seed}, draw {k}: {a:?} against {b:?}");
        }
    }
}

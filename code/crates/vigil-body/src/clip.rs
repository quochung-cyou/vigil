//! Sampling clips and mixing layers, with the semantics of three.js's
//! AnimationMixer (the website plays the same clips):
//!
//! - before the first key a channel holds the first value, after the last
//!   key the last value; STEP holds the key at or before the time, LINEAR
//!   lerps (slerps rotations), CUBICSPLINE is the glTF Hermite spline;
//! - layers accumulate per property in order: the first is copied, each
//!   next one is mixed in with t = w / (accumulated weight + w); when the
//!   weights sum below 1 the result is mixed toward the rest pose by the
//!   remainder (three.js `PropertyMixer`).

use crate::asset::{Channel, Character, Clip, Interpolation, Property};
use crate::math::{lerp3, quat_normalize, slerp, Quat, Vec3};

/// Local transforms of every node.
#[derive(Clone, Debug)]
pub struct LocalPose {
    pub t: Vec<Vec3>,
    pub r: Vec<Quat>,
    pub s: Vec<Vec3>,
}

impl LocalPose {
    pub fn rest(c: &Character) -> LocalPose {
        LocalPose {
            t: c.nodes.iter().map(|n| n.t).collect(),
            r: c.nodes.iter().map(|n| n.r).collect(),
            s: c.nodes.iter().map(|n| n.s).collect(),
        }
    }
}

/// First and last key time of a clip, s.
pub fn key_span(clip: &Clip) -> (f32, f32) {
    let mut lo = f32::INFINITY;
    let mut hi = 0.0f32;
    for ch in &clip.channels {
        if let (Some(&a), Some(&b)) = (ch.times.first(), ch.times.last()) {
            lo = lo.min(a);
            hi = hi.max(b);
        }
    }
    if lo.is_finite() {
        (lo, hi)
    } else {
        (0.0, 0.0)
    }
}

/// A looping clip's time wrapped into its key span: recorded walk times only
/// grow (so frames interpolate linearly), the cycle repeats over
/// [first key, last key) (the last key closes the loop).
pub fn clip_time(clip: &Clip, time: f32) -> f32 {
    let (lo, hi) = key_span(clip);
    let period = hi - lo;
    if period > 0.0 {
        lo + (time - lo).rem_euclid(period)
    } else {
        lo
    }
}

/// Value of a channel at `time` (3 or 4 components).
pub fn sample(ch: &Channel, time: f32) -> [f32; 4] {
    let w = ch.width();
    let n = ch.times.len();
    let stride = if ch.interpolation == Interpolation::CubicSpline { 3 * w } else { w };
    // The value of key k (its middle element for cubic splines).
    let value = |k: usize| -> [f32; 4] {
        let base = k * stride + if ch.interpolation == Interpolation::CubicSpline { w } else { 0 };
        let mut v = [0.0f32; 4];
        v[..w].copy_from_slice(&ch.values[base..base + w]);
        v
    };
    if n == 0 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    if time <= ch.times[0] || n == 1 {
        return value(0);
    }
    if time >= ch.times[n - 1] {
        return value(n - 1);
    }
    // Key interval [k, k + 1] containing `time`.
    let k = match ch.times.binary_search_by(|t| t.partial_cmp(&time).unwrap_or(std::cmp::Ordering::Less)) {
        Ok(i) => return value(i),
        Err(i) => i - 1,
    };
    let (t0, t1) = (ch.times[k], ch.times[k + 1]);
    let u = (time - t0) / (t1 - t0);
    match ch.interpolation {
        Interpolation::Step => value(k),
        Interpolation::Linear => {
            let (a, b) = (value(k), value(k + 1));
            if ch.property == Property::Rotation {
                slerp(a, b, u)
            } else {
                let v = lerp3([a[0], a[1], a[2]], [b[0], b[1], b[2]], u);
                [v[0], v[1], v[2], 0.0]
            }
        }
        Interpolation::CubicSpline => {
            let dt = t1 - t0;
            let at = |k: usize, part: usize, i: usize| ch.values[k * stride + part * w + i];
            let (u2, u3) = (u * u, u * u * u);
            let (h00, h10, h01, h11) = (2.0 * u3 - 3.0 * u2 + 1.0, u3 - 2.0 * u2 + u, -2.0 * u3 + 3.0 * u2, u3 - u2);
            let mut v = [0.0f32; 4];
            for (i, vi) in v.iter_mut().enumerate().take(w) {
                // value(k), out-tangent(k), value(k+1), in-tangent(k+1).
                *vi = h00 * at(k, 1, i) + h10 * dt * at(k, 2, i) + h01 * at(k + 1, 1, i) + h11 * dt * at(k + 1, 0, i);
            }
            if ch.property == Property::Rotation {
                v = quat_normalize(v);
            }
            v
        }
    }
}

/// One clip layer to mix: clip index in the character, time, weight.
#[derive(Clone, Copy, Debug)]
pub struct Layer {
    pub clip: usize,
    pub time: f32,
    pub weight: f32,
}

/// Mix `layers` (in order) into the local pose of every node.
pub fn mix(c: &Character, layers: &[Layer]) -> LocalPose {
    let mut pose = LocalPose::rest(c);
    let n = c.nodes.len();
    // Accumulated value and weight per node property (t, r, s).
    let mut acc_w = vec![[0.0f32; 3]; n];
    for layer in layers {
        if !(layer.weight > 0.0) {
            continue;
        }
        let clip = &c.clips[layer.clip];
        for ch in &clip.channels {
            let v = sample(ch, layer.time);
            let slot = match ch.property {
                Property::Translation => 0,
                Property::Rotation => 1,
                Property::Scale => 2,
            };
            let cum = acc_w[ch.node][slot];
            let w = layer.weight;
            let node = ch.node;
            if cum == 0.0 {
                match ch.property {
                    Property::Translation => pose.t[node] = [v[0], v[1], v[2]],
                    Property::Rotation => pose.r[node] = v,
                    Property::Scale => pose.s[node] = [v[0], v[1], v[2]],
                }
            } else {
                let mix_t = w / (cum + w);
                match ch.property {
                    Property::Translation => pose.t[node] = lerp3(pose.t[node], [v[0], v[1], v[2]], mix_t),
                    Property::Rotation => pose.r[node] = slerp(pose.r[node], v, mix_t),
                    Property::Scale => pose.s[node] = lerp3(pose.s[node], [v[0], v[1], v[2]], mix_t),
                }
            }
            acc_w[node][slot] = cum + w;
        }
    }
    // Below a total weight of 1, mix toward the rest pose by the remainder.
    for (i, w) in acc_w.iter().enumerate() {
        let rest = &c.nodes[i];
        if w[0] > 0.0 && w[0] < 1.0 {
            pose.t[i] = lerp3(pose.t[i], rest.t, 1.0 - w[0]);
        }
        if w[1] > 0.0 && w[1] < 1.0 {
            pose.r[i] = slerp(pose.r[i], rest.r, 1.0 - w[1]);
        }
        if w[2] > 0.0 && w[2] < 1.0 {
            pose.s[i] = lerp3(pose.s[i], rest.s, 1.0 - w[2]);
        }
    }
    pose
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset::Channel;

    fn ch(interpolation: Interpolation, property: Property, times: Vec<f32>, values: Vec<f32>) -> Channel {
        Channel {
            node: 0,
            property,
            interpolation,
            times,
            values,
        }
    }

    #[test]
    fn linear_and_step_sampling() {
        let c = ch(Interpolation::Linear, Property::Translation, vec![0.0, 1.0], vec![0.0, 0.0, 0.0, 2.0, 4.0, 6.0]);
        assert_eq!(sample(&c, 0.5)[..3], [1.0, 2.0, 3.0]);
        assert_eq!(sample(&c, -1.0)[..3], [0.0, 0.0, 0.0]);
        assert_eq!(sample(&c, 9.0)[..3], [2.0, 4.0, 6.0]);
        let s = ch(Interpolation::Step, Property::Translation, vec![0.0, 1.0], vec![0.0, 0.0, 0.0, 2.0, 4.0, 6.0]);
        assert_eq!(sample(&s, 0.99)[..3], [0.0, 0.0, 0.0]);
        assert_eq!(sample(&s, 1.0)[..3], [2.0, 4.0, 6.0]);
    }

    #[test]
    fn cubic_spline_passes_through_keys() {
        // in, value, out per key.
        let v = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 3.0, 3.0, 3.0, 0.0, 0.0, 0.0];
        let c = ch(Interpolation::CubicSpline, Property::Translation, vec![0.0, 2.0], v);
        assert!((sample(&c, 0.0)[0] - 1.0).abs() < 1e-6);
        assert!((sample(&c, 2.0)[0] - 3.0).abs() < 1e-6);
        assert!((sample(&c, 1.0)[0] - 2.0).abs() < 1e-6);
    }
}

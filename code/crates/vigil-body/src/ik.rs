//! Contacts the clips cannot know, solved on the mixed pose and recorded as
//! bone overrides (so every consumer draws the same correction):
//!
//! - **Seated feet on the floor.** A seated clip hangs the lower legs below
//!   the seat at the clip's own knee angle; on a real bed edge or chair the
//!   seat height differs, so each leg is solved with two-bone IK (hip, knee,
//!   ankle; the knee bends in its clip plane) to put the ankle at the
//!   character's standing ankle height above the floor (z = 0, single-floor
//!   apartments), with the foot kept at its clip orientation in the world.
//! - **Hands on the walker grips.** Walking with the aid, each arm is solved
//!   (shoulder, elbow, wrist; the elbow bends as in the clip) to put the
//!   wrist a palm's length behind its grip, and the hand turned toward it.
//!
//! Each correction is blended by the weight of the clip it belongs to, so it
//! fades in and out with the cross-fade.

use crate::library::Library;
use crate::math::{
    add, dot, mat_rotation, norm, normalize, quat_between, quat_conj, quat_mul, quat_rotate, scale, slerp, sub,
    translation, Quat, Vec3,
};
use crate::pose::{evaluate, Posed};
use crate::rig::{CharacterId, Lod};
use vigil_contract::{BodyPose, BoneRotation, PersonFrame};

/// Seated clips (support "seat").
pub const SEAT_CLIPS: [&str; 2] = ["SittingOnBedEdge", "SittingInChair"];
pub const AID_CLIP: &str = "WalkingWithAid";
/// The wrist sits this fraction of the palm (wrist to knuckles) behind the grip [D].
pub const GRIP_PALM_FRACTION: f32 = 0.7;

/// What a person touches that the clips do not know.
#[derive(Clone, Copy, Debug, Default)]
pub struct Contacts {
    /// The walker's two grips in the simulator frame: (person's left, right).
    pub grips: Option<[Vec3; 2]>,
}

/// Two-bone IK: the middle joint for a chain from `root` to `target` with
/// segment lengths `a`, `b`, bending toward `pole`. Returns (middle, end);
/// the end stops short when the target is out of reach.
pub fn two_bone(root: Vec3, target: Vec3, a: f32, b: f32, pole: Vec3) -> (Vec3, Vec3) {
    let d = sub(target, root);
    let dist = norm(d).clamp((a - b).abs() + 1e-5, a + b - 1e-5);
    let dir = normalize(d);
    let x = (a * a - b * b + dist * dist) / (2.0 * dist);
    let h = (a * a - x * x).max(0.0).sqrt();
    let pole_off = sub(pole, root);
    let q = normalize(sub(pole_off, scale(dir, dot(pole_off, dir))));
    (add(add(root, scale(dir, x)), scale(q, h)), add(root, scale(dir, dist)))
}

fn weight_of(body: &BodyPose, clips: &[&str]) -> f32 {
    body.layers.iter().filter(|l| clips.contains(&l.clip.as_str())).map(|l| l.weight).sum::<f32>().min(1.0)
}

fn world_rot(posed: &Posed, node: usize) -> Quat {
    mat_rotation(&posed.node_world[node])
}

fn head(posed: &Posed, node: usize) -> Vec3 {
    translation(&posed.node_world[node])
}

/// A solved three-bone chain: new local rotations of the upper, lower and end bones.
struct Chain {
    upper: (usize, Quat),
    lower: (usize, Quat),
    end: (usize, Quat),
}

/// Solve upper → lower → end so the end bone's head reaches `target`;
/// `end_world` is the end bone's new world rotation (given the new chain).
fn solve_chain(posed: &Posed, upper: usize, lower: usize, end: usize, target: Vec3, end_world: impl Fn(Vec3, Quat) -> Quat) -> Chain {
    let c = &posed.figure.asset;
    let parent = c.nodes[upper].parent.expect("chain root has a parent");
    let (h, k, a) = (head(posed, upper), head(posed, lower), head(posed, end));
    let (la, lb) = (norm(sub(k, h)), norm(sub(a, k)));
    let (k2, a2) = two_bone(h, target, la, lb, k);
    let d1 = quat_between(sub(k, h), sub(k2, h));
    let r_upper = quat_mul(d1, world_rot(posed, upper));
    let lower_dir = quat_rotate(d1, sub(a, k));
    let d2 = quat_between(lower_dir, sub(a2, k2));
    let r_lower = quat_mul(d2, quat_mul(d1, world_rot(posed, lower)));
    let r_end = end_world(a2, world_rot(posed, end));
    let r_parent = world_rot(posed, parent);
    Chain {
        upper: (upper, quat_mul(quat_conj(r_parent), r_upper)),
        lower: (lower, quat_mul(quat_conj(r_upper), r_lower)),
        end: (end, quat_mul(quat_conj(r_lower), r_end)),
    }
}

fn push_blended(out: &mut Vec<BoneRotation>, posed: &Posed, chain: Chain, w: f32) {
    let c = &posed.figure.asset;
    for (node, q) in [chain.upper, chain.lower, chain.end] {
        let blended = slerp(posed.local_r[node], q, w);
        out.push(BoneRotation {
            bone: c.nodes[node].name.clone(),
            rotation: blended,
        });
    }
}

/// The overrides for `body` (its own overrides are ignored and replaced).
pub fn solve(lib: &Library, p: &PersonFrame, body: &BodyPose, contacts: &Contacts) -> Vec<BoneRotation> {
    let seat_w = weight_of(body, &SEAT_CLIPS);
    let aid_w = if contacts.grips.is_some() { weight_of(body, &[AID_CLIP]) } else { 0.0 };
    if seat_w <= 0.0 && aid_w <= 0.0 {
        return Vec::new();
    }
    let Some(id) = CharacterId::from_name(&body.character) else {
        return Vec::new();
    };
    let plain = BodyPose {
        overrides: Vec::new(),
        ..body.clone()
    };
    let Ok(posed) = evaluate(lib, Lod::Lod0, p, &plain) else {
        return Vec::new();
    };
    let fig = lib.figure(id, Lod::Lod0);
    let c = &fig.asset;
    let node = |name: &str| c.node(name).expect("rig bone");
    let mut out = Vec::new();

    if seat_w > 0.0 {
        let floor_ankle = fig.standing_ankle_m * body.scale;
        for s in ["l", "r"] {
            let (thigh, calf, foot) = (node(&format!("thigh_{s}")), node(&format!("calf_{s}")), node(&format!("foot_{s}")));
            let (h, a) = (head(&posed, thigh), head(&posed, foot));
            let reach = norm(sub(head(&posed, calf), h)) + norm(sub(a, head(&posed, calf)));
            let mut target = [a[0], a[1], floor_ankle];
            // Out of reach (a very high seat): keep the height, pull the foot in.
            let d = sub(target, h);
            if norm(d) > reach * 0.999 {
                let dz = d[2].abs().min(reach * 0.999);
                let horiz = ((reach * 0.999).powi(2) - dz * dz).max(0.0).sqrt();
                let hd = normalize([d[0], d[1], 0.0]);
                target = [h[0] + hd[0] * horiz, h[1] + hd[1] * horiz, h[2] - dz];
            }
            let chain = solve_chain(&posed, thigh, calf, foot, target, |_, r_foot| r_foot);
            push_blended(&mut out, &posed, chain, seat_w);
        }
    }

    if aid_w > 0.0 {
        let grips = contacts.grips.expect("checked");
        for (i, s) in ["l", "r"].into_iter().enumerate() {
            let (upper, lower, hand) = (node(&format!("upperarm_{s}")), node(&format!("lowerarm_{s}")), node(&format!("hand_{s}")));
            let knuckle = node(&format!("middle_01_{s}"));
            let shoulder = head(&posed, upper);
            let palm = norm(sub(head(&posed, knuckle), head(&posed, hand)));
            let grip = grips[i];
            let back = normalize(sub(shoulder, grip));
            let target = add(grip, scale(back, palm * GRIP_PALM_FRACTION));
            let hand_axis = sub(head(&posed, knuckle), head(&posed, hand));
            // Turn the hand so its wrist-to-knuckle axis points at the grip.
            let chain = solve_chain(&posed, upper, lower, hand, target, |wrist, r_hand| {
                quat_mul(quat_between(hand_axis, sub(grip, wrist)), r_hand)
            });
            push_blended(&mut out, &posed, chain, aid_w);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_bone_reaches_and_bends_toward_the_pole() {
        let (m, e) = two_bone([0.0, 0.0, 0.0], [0.0, 0.0, -0.6], 0.4, 0.4, [1.0, 0.0, -0.3]);
        assert!((norm(sub(e, [0.0, 0.0, -0.6]))) < 1e-5);
        assert!((norm(m) - 0.4).abs() < 1e-5 && (norm(sub(e, m)) - 0.4).abs() < 1e-5);
        assert!(m[0] > 0.0, "knee toward the pole: {m:?}");
    }
}

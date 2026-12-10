//! Where a sleeper lies (vigil-body `bed::lying_place`), on the real bodies.

use vigil_body::bed::{self, Bed, HEAD_TO_HEAD_END_M};
use vigil_body::pose::evaluate;
use vigil_body::rig::{CharacterId, Lod};
use vigil_body::{library, still};
use vigil_contract::{DuvetCover, LyingSide, PersonFrame, Posture};
use vigil_core::state::{PersonState, Role};

/// A bed turned 30° in the room, so the frames cannot line up by accident.
const BED: Bed = Bed { center: [1.4, 2.2], yaw_rad: 0.52, length_m: 2.05, width_m: 0.95, top_m: 0.55 };

#[test]
fn every_sleeper_has_the_head_at_the_pillow_and_the_trunk_mid_mattress() {
    let lib = library();
    for c in CharacterId::ALL {
        let role = if vigil_body::rig::STAFF.contains(&c) { Role::Staff } else { Role::Resident };
        let id = (0..400).map(|i| format!("p{i}")).find(|s| vigil_body::rig::character_for(s, role) == c).unwrap();
        for side in [LyingSide::Supine, LyingSide::Left, LyingSide::Right, LyingSide::Prone] {
            for scale in [0.92f32, 1.0, 1.06] {
                let mut p = PersonFrame {
                    id: id.clone(),
                    role,
                    position: [0.0, 0.0],
                    yaw_rad: 0.0,
                    support_height_m: BED.top_m,
                    posture: Posture::Lying,
                    truth_state: PersonState::LyingInBed,
                    breath_m: 0.0,
                    breath_abdomen_m: 0.0,
                    lying_side: side,
                    duvet: DuvetCover::Auto,
                    body: None,
                };
                let clip = vigil_body::rig::clip_for_person(&p);
                let (pos, yaw) = bed::lying_place(lib, c, clip, scale, &BED, 0.0, 0.0).unwrap();
                p.position = pos;
                p.yaw_rad = yaw;
                let mut body = still(&p, 0.0);
                body.scale = scale;
                let posed = evaluate(lib, Lod::Lod0, &p, &body).unwrap();
                // Along: the nearest head skin to the head end is the pillow gap away.
                let gate = vigil_body::breath::torso_gate(&posed.figure.asset).unwrap();
                let (mut head_u, mut lo_v, mut hi_v) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY);
                for (i, part) in posed.figure.asset.parts.iter().enumerate() {
                    if part.alpha_mask {
                        continue;
                    }
                    for (v, x) in posed.skin_part(i).positions.iter().enumerate() {
                        let (u, w) = BED.local([x[0] as f32, x[1] as f32]);
                        let heaviest = (0..4).max_by(|&a, &b| part.weights[v][a].total_cmp(&part.weights[v][b])).unwrap();
                        let bone = &posed.figure.asset.nodes[posed.figure.asset.joints[part.joints[v][heaviest] as usize]].name;
                        if vigil_body::rig::body_region(bone) == "head" {
                            head_u = head_u.min(u);
                        }
                        if gate(part, v) >= 0.5 {
                            lo_v = lo_v.min(w);
                            hi_v = hi_v.max(w);
                        }
                    }
                }
                assert!((head_u - HEAD_TO_HEAD_END_M).abs() < 0.005, "{} {clip} ×{scale}: head top {head_u:.3} m from the head end", c.name());
                let mid = (lo_v + hi_v) / 2.0;
                assert!(mid.abs() < 0.005, "{} {clip} ×{scale}: torso middle {mid:.3} m off the bed's axis", c.name());
                // And the drawn offsets move it by exactly that.
                let (moved, _) = bed::lying_place(lib, c, clip, scale, &BED, 0.12, -0.08).unwrap();
                let (du, dv) = (BED.local(moved).0 - BED.local(pos).0, BED.local(moved).1 - BED.local(pos).1);
                assert!((du - 0.12).abs() < 1e-5 && (dv + 0.08).abs() < 1e-5);
            }
        }
    }
}

//! Furniture and the walker as boxes, cylinders and tubes, from the layout's
//! footprint (`sizeM` = [width along local x, depth along local y, height]),
//! position and yaw.
//!
//! Local conventions:
//! - Seats (armchair, sofa, dining chair) face local −y with the backrest
//!   along local +y and armrests at ±x: the contract rule, shared with the
//!   web 3D view and vigil-day (`Furniture::seat_facing_rad` = yaw − π/2).
//!   The wheelchair follows the same rule [D].
//! - The bed's head end is local −x (where the resident's head lies in this
//!   layout) [D].
//! - The walker's local +x points away from its user, who stands at the open
//!   −x side; its yaw follows the user's [D].
//!
//! Part dimensions not in the layout (mattress thickness, seat height, tube
//! diameter, …) are typical values [D], named below.

use crate::geometry::{Shape, V3};
use crate::scene::{Class, Material, Object, Prim};
use vigil_contract::{Furniture, FurnitureKind};

/// Mattress thickness, m [D].
pub const MATTRESS_M: f64 = 0.18;
/// Bed frame: leg height (gap under the frame), headboard top and thickness, m [D].
pub const BED_LEG_M: f64 = 0.12;
pub const HEADBOARD_TOP_M: f64 = 0.95;
pub const HEADBOARD_THICK_M: f64 = 0.05;
/// Seat height of armchair, sofa and dining chair, m [D].
pub const SEAT_M: f64 = 0.43;
/// Walker tube radius (Ø25 mm aluminium), wheel radius (Ø125 mm), m [D].
pub const WALKER_TUBE_R_M: f64 = 0.0125;
pub const WALKER_WHEEL_R_M: f64 = 0.0625;

/// A footprint frame: centre on the floor, heading `yaw`.
struct Local {
    c: V3,
    fwd: V3,
    left: V3,
    yaw: f64,
}

impl Local {
    fn new(position: [f32; 2], yaw: f32) -> Self {
        let yaw = yaw as f64;
        Local {
            c: V3::new(position[0] as f64, position[1] as f64, 0.0),
            fwd: V3::heading(yaw),
            left: V3::heading(yaw + std::f64::consts::FRAC_PI_2),
            yaw,
        }
    }
    fn p(&self, x: f64, y: f64, z: f64) -> V3 {
        self.c + self.fwd * x + self.left * y + V3::Z * z
    }
    /// Box spanning local [x0, x1] × [y0, y1] × [z0, z1].
    fn bx(&self, x: [f64; 2], y: [f64; 2], z: [f64; 2]) -> Shape {
        Shape::Box {
            c: self.p(
                (x[0] + x[1]) / 2.0,
                (y[0] + y[1]) / 2.0,
                (z[0] + z[1]) / 2.0,
            ),
            half: V3::new(
                (x[1] - x[0]) / 2.0,
                (y[1] - y[0]) / 2.0,
                (z[1] - z[0]) / 2.0,
            ),
            yaw: self.yaw,
        }
    }
    fn tube(&self, a: [f64; 3], b: [f64; 3], r: f64) -> Shape {
        Shape::Cylinder {
            a: self.p(a[0], a[1], a[2]),
            b: self.p(b[0], b[1], b[2]),
            r,
        }
    }
}

/// Segmentation class of a furniture kind.
pub fn class_of(kind: FurnitureKind) -> Class {
    match kind {
        FurnitureKind::Bed => Class::Bed,
        FurnitureKind::Walker => Class::Walker,
        _ => Class::Furniture,
    }
}

/// One furniture item at `position`/`yaw` (the layout pose, or a movable
/// object's frame pose).
pub fn furniture(f: &Furniture, position: [f32; 2], yaw: f32) -> Object {
    let l = Local::new(position, yaw);
    let [w, d, h] = f.size_m.map(|v| v as f64);
    let (hx, hy) = (w / 2.0, d / 2.0);
    let dark = Material::DarkFurniture;
    let full = |m: Material| vec![Prim::new(l.bx([-hx, hx], [-hy, hy], [0.0, h]), m)];
    let prims = match f.kind {
        FurnitureKind::Bed => bed(&l, w, d, h),
        FurnitureKind::Nightstand | FurnitureKind::Wardrobe => full(dark),
        FurnitureKind::RobotDock => full(Material::RobotShell),
        FurnitureKind::Toilet | FurnitureKind::Sink => full(Material::WhiteWall),
        FurnitureKind::Armchair => seat(&l, w, d, h, 0.18, 0.13),
        FurnitureKind::Sofa => seat(&l, w, d, h, 0.22, 0.18),
        FurnitureKind::DiningChair => seat(&l, w, d, h, 0.05, 0.0),
        FurnitureKind::Table => table(&l, w, d, h),
        FurnitureKind::FloorLamp => lamp(&l, w.min(d) / 2.0, h),
        FurnitureKind::Plant => plant(&l, w.min(d) / 2.0, h),
        FurnitureKind::Walker => walker(&l, w, d, h),
        FurnitureKind::Wheelchair => wheelchair(&l, w, d),
    };
    Object::new(class_of(f.kind), prims)
}

fn bed(l: &Local, w: f64, d: f64, h: f64) -> Vec<Prim> {
    let (hx, hy) = (w / 2.0, d / 2.0);
    let dark = Material::DarkFurniture;
    let frame_top = h - MATTRESS_M;
    let leg = 0.06;
    let mut v = vec![
        Prim::new(l.bx([-hx, hx], [-hy, hy], [BED_LEG_M, frame_top]), dark),
        Prim::new(
            l.bx(
                [-hx + 0.02, hx - 0.02],
                [-hy + 0.02, hy - 0.02],
                [frame_top, h],
            ),
            Material::Bedding,
        ),
        Prim::new(
            l.bx(
                [-hx, -hx + HEADBOARD_THICK_M],
                [-hy, hy],
                [0.0, HEADBOARD_TOP_M],
            ),
            dark,
        ),
    ];
    for (x, y) in [
        (hx - leg, hy - leg),
        (hx - leg, -hy),
        (-hx, hy - leg),
        (-hx, -hy),
    ] {
        v.push(Prim::new(
            l.bx([x, x + leg], [y, y + leg], [0.0, BED_LEG_M]),
            dark,
        ));
    }
    v
}

/// Armrest height above the seat, m [D].
pub const ARM_ABOVE_SEAT_M: f64 = 0.22;

/// A seat facing local −y: seat block between the arms, backrest along
/// local +y (`back` thick, across the full width), armrests at ±x (`arm`
/// wide over the full depth; 0 = none). Upholstered pieces are solid to the
/// floor [D].
fn seat(l: &Local, w: f64, d: f64, h: f64, back: f64, arm: f64) -> Vec<Prim> {
    let (hx, hy) = (w / 2.0, d / 2.0);
    let dark = Material::DarkFurniture;
    let mut v = vec![
        Prim::new(l.bx([-hx + arm, hx - arm], [-hy, hy], [0.0, SEAT_M]), dark),
        Prim::new(l.bx([-hx, hx], [hy - back, hy], [SEAT_M, h]), dark),
    ];
    if arm > 0.0 {
        for x in [[-hx, -hx + arm], [hx - arm, hx]] {
            v.push(Prim::new(
                l.bx(x, [-hy, hy], [0.0, SEAT_M + ARM_ABOVE_SEAT_M]),
                dark,
            ));
        }
    }
    v
}

fn table(l: &Local, w: f64, d: f64, h: f64) -> Vec<Prim> {
    let (hx, hy, leg, top) = (w / 2.0, d / 2.0, 0.05, 0.04);
    let dark = Material::DarkFurniture;
    let mut v = vec![Prim::new(l.bx([-hx, hx], [-hy, hy], [h - top, h]), dark)];
    for (x, y) in [
        (hx - leg, hy - leg),
        (hx - leg, -hy),
        (-hx, hy - leg),
        (-hx, -hy),
    ] {
        v.push(Prim::new(
            l.bx([x, x + leg], [y, y + leg], [0.0, h - top]),
            dark,
        ));
    }
    v
}

fn lamp(l: &Local, r: f64, h: f64) -> Vec<Prim> {
    let metal = Material::MetalFrame;
    let shade_h = 0.30;
    vec![
        Prim::new(l.tube([0.0, 0.0, 0.0], [0.0, 0.0, 0.03], 0.9 * r), metal),
        Prim::new(
            l.tube([0.0, 0.0, 0.03], [0.0, 0.0, h - shade_h], 0.012),
            metal,
        ),
        Prim::new(
            l.tube([0.0, 0.0, h - shade_h], [0.0, 0.0, h], r),
            Material::Bedding,
        ),
    ]
}

fn plant(l: &Local, r: f64, h: f64) -> Vec<Prim> {
    let pot_h = 0.32;
    vec![
        Prim::new(
            l.tube([0.0, 0.0, 0.0], [0.0, 0.0, pot_h], 0.7 * r),
            Material::DarkFurniture,
        ),
        Prim::new(
            Shape::Sphere {
                c: l.p(0.0, 0.0, h - r),
                r,
            },
            Material::Foliage,
        ),
        Prim::new(
            Shape::Sphere {
                c: l.p(0.05, -0.05, (pot_h + h - r) / 2.0 + 0.05),
                r: 0.7 * r,
            },
            Material::Foliage,
        ),
    ]
}

/// Walker foam grips: length forward from the rear post and radius [D].
pub const WALKER_GRIP_LENGTH_M: f64 = 0.14;
pub const WALKER_GRIP_R_M: f64 = 0.018;
/// Top rail below the grips, low rail and front cross bar heights, wheel
/// width, m [D].
pub const WALKER_RAIL_DROP_M: f64 = 0.05;
pub const WALKER_LOW_RAIL_M: f64 = 0.30;
pub const WALKER_CROSS_BAR_M: f64 = 0.55;
pub const WALKER_WHEEL_WIDTH_M: f64 = 0.03;

/// What a walker part is made of: the aluminium frame, a foam grip, a wheel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WalkerPartKind {
    Frame,
    Grip,
    Wheel,
}

/// One walker part, a round bar from `a` to `b` of radius `r` (the grips are
/// capsules, the rest cylinders), in the walker's local frame: x forward
/// (away from its user, who stands at −x), y left, z up.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct WalkerPart {
    pub kind: WalkerPartKind,
    pub a: [f64; 3],
    pub b: [f64; 3],
    pub r: f64,
}

/// The walker, the one definition both the renderer and the website draw
/// (`vigil_walker_spec` writes it for the website, whose test compares):
/// a four-legged walker for a footprint `len` along its heading (`sizeM[0]`),
/// `wid` across it (`sizeM[1]`) and `h` tall. Two side frames (front leg on
/// a wheel, rear leg to the floor, top rail, low rail), a foam grip forward
/// from each rear post top, a front wheel on each side, a front cross bar.
pub fn walker_parts(len: f64, wid: f64, h: f64) -> Vec<WalkerPart> {
    use WalkerPartKind::*;
    let (x, y, r) = (
        len / 2.0 - WALKER_TUBE_R_M,
        wid / 2.0 - WALKER_TUBE_R_M,
        WALKER_TUBE_R_M,
    );
    let rail = h - WALKER_RAIL_DROP_M;
    let half_wheel = WALKER_WHEEL_WIDTH_M / 2.0;
    let part = |kind, a, b, r| WalkerPart { kind, a, b, r };
    let mut v = Vec::new();
    for s in [-y, y] {
        v.push(part(Frame, [x, s, 2.0 * WALKER_WHEEL_R_M], [x, s, rail], r));
        v.push(part(Frame, [-x, s, 0.0], [-x, s, h], r));
        v.push(part(Frame, [-x, s, rail], [x, s, rail], r));
        v.push(part(Frame, [-x, s, WALKER_LOW_RAIL_M], [x, s, WALKER_LOW_RAIL_M], r));
        v.push(part(Grip, [-x, s, h], [-x + WALKER_GRIP_LENGTH_M, s, h], WALKER_GRIP_R_M));
        v.push(part(
            Wheel,
            [x, s - half_wheel, WALKER_WHEEL_R_M],
            [x, s + half_wheel, WALKER_WHEEL_R_M],
            WALKER_WHEEL_R_M,
        ));
    }
    v.push(part(Frame, [x, -y, WALKER_CROSS_BAR_M], [x, y, WALKER_CROSS_BAR_M], r));
    v
}

/// Grip centres in the walker's local frame, (local +y, local −y): while a
/// person pushes it (walker heading = their heading) their (left, right).
/// The midpoints of `walker_parts`' two grips (test), written in closed
/// form so the posing code gets exactly the values it always had.
pub fn walker_grips_local(len: f64, wid: f64, h: f64) -> [[f64; 3]; 2] {
    let x = len / 2.0 - WALKER_TUBE_R_M;
    let y = wid / 2.0 - WALKER_TUBE_R_M;
    let gx = -x + WALKER_GRIP_LENGTH_M / 2.0;
    [[gx, y, h], [gx, -y, h]]
}

/// The centres of a walker's two grips in the world, (local +y, local −y):
/// while a person pushes it (walker heading = their heading) that is their
/// (left, right). The same geometry `walker` draws.
pub fn walker_grips(f: &Furniture, position: [f32; 2], yaw: f32) -> [V3; 2] {
    let l = Local::new(position, yaw);
    let [len, wid, h] = f.size_m.map(|v| v as f64);
    walker_grips_local(len, wid, h).map(|p| l.p(p[0], p[1], p[2]))
}

fn walker(l: &Local, len: f64, wid: f64, h: f64) -> Vec<Prim> {
    walker_parts(len, wid, h)
        .into_iter()
        .map(|p| match p.kind {
            WalkerPartKind::Frame => Prim::new(l.tube(p.a, p.b, p.r), Material::MetalFrame),
            WalkerPartKind::Grip => Prim::new(
                Shape::Capsule {
                    a: l.p(p.a[0], p.a[1], p.a[2]),
                    b: l.p(p.b[0], p.b[1], p.b[2]),
                    r: p.r,
                },
                Material::DarkFurniture,
            ),
            WalkerPartKind::Wheel => Prim::new(l.tube(p.a, p.b, p.r), Material::DarkFurniture),
        })
        .collect()
}

/// Wheelchair facing local −y like the other seats: seat, backrest along
/// +y, two Ø0.6 m rear wheels, front casters, armrests.
fn wheelchair(l: &Local, w: f64, d: f64) -> Vec<Prim> {
    let (hx, hy) = (w / 2.0, d / 2.0);
    let (metal, dark) = (Material::MetalFrame, Material::DarkFurniture);
    let (wheel_r, seat) = (0.30, 0.48);
    let inner = [-hx + 0.08, hx - 0.08];
    let mut v = vec![
        Prim::new(l.bx(inner, [-(hy - 0.25), 0.22], [seat - 0.04, seat]), dark),
        Prim::new(l.bx(inner, [0.22, 0.27], [seat, seat + 0.45]), dark),
    ];
    for s in [-hx + 0.03, hx - 0.03] {
        let k = s.signum();
        let wheel = [s - 0.015 * k, s + 0.015 * k].map(|x| [x, 0.15, wheel_r]);
        v.push(Prim::new(l.tube(wheel[0], wheel[1], wheel_r), metal));
        let caster = [s - 0.05 * k, -(hy - 0.1)];
        v.push(Prim::new(
            l.tube(
                [caster[0], caster[1], 0.0],
                [caster[0], caster[1], 0.10],
                0.05,
            ),
            dark,
        ));
        let rest = s - 0.06 * k;
        v.push(Prim::new(
            l.tube(
                [rest, 0.25, seat + 0.2],
                [rest, -(hy - 0.3), seat + 0.2],
                0.015,
            ),
            metal,
        ));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Ray;
    use crate::scene::Scene;

    fn item(kind: FurnitureKind, size: [f32; 3]) -> Furniture {
        Furniture {
            id: "x".into(),
            kind,
            position: [0.0, 0.0],
            yaw_rad: 0.0,
            size_m: size,
            movable: false,
        }
    }

    fn down(scene: &Scene, x: f64, y: f64) -> Option<(Class, f64)> {
        let r = Ray {
            o: V3::new(x, y, 3.0),
            d: V3::new(0.0, 0.0, -1.0),
        };
        scene.intersect(&r, 10.0).map(|h| (h.class, h.p.z))
    }

    #[test]
    fn bed_top_is_the_mattress_at_the_layout_height() {
        let bed = item(FurnitureKind::Bed, [2.05, 0.95, 0.55]);
        let scene = Scene {
            objects: vec![furniture(&bed, bed.position, bed.yaw_rad)],
        };
        let (c, z) = down(&scene, 0.3, 0.0).unwrap();
        assert_eq!(c, Class::Bed);
        assert!((z - 0.55).abs() < 1e-6, "{z}");
        // The headboard rises at the −x end.
        assert!((down(&scene, -1.0, 0.0).unwrap().1 - HEADBOARD_TOP_M).abs() < 1e-9);
    }

    /// Contract rule: seats face local −y. The sofa's backrest runs along its
    /// long side at +y, its arms close the ±x ends, and it is sat on from −y.
    #[test]
    fn sofa_faces_local_minus_y_with_the_back_along_its_length() {
        let sofa = item(FurnitureKind::Sofa, [1.6, 0.8, 0.85]);
        let scene = Scene {
            objects: vec![furniture(&sofa, sofa.position, sofa.yaw_rad)],
        };
        let top = |x, y| down(&scene, x, y).unwrap().1;
        for x in [-0.4, 0.0, 0.4] {
            assert!((top(x, 0.35) - 0.85).abs() < 1e-6, "back at x = {x}");
            assert!((top(x, -0.3) - SEAT_M).abs() < 1e-9, "seat at x = {x}");
        }
        for x in [-0.75, 0.75] {
            assert!(
                (top(x, -0.3) - (SEAT_M + ARM_ABOVE_SEAT_M)).abs() < 1e-9,
                "arm at {x}"
            );
        }
        assert!((sofa.seat_facing_rad() + std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    }

    #[test]
    fn walker_is_open_between_its_side_frames() {
        let w = item(FurnitureKind::Walker, [0.6, 0.55, 0.85]);
        let scene = Scene {
            objects: vec![furniture(&w, w.position, w.yaw_rad)],
        };
        assert_eq!(down(&scene, 0.0, 0.0), None, "the user steps in here");
        let (c, z) = down(&scene, 0.0, 0.55 / 2.0 - WALKER_TUBE_R_M).unwrap();
        assert_eq!(c, Class::Walker);
        assert!(z > 0.75 && z < 0.85, "top rail at {z}");
    }

    /// The grip centres the posing code uses are the drawn grips' midpoints,
    /// at the rear (−x, the user's side), left first.
    #[test]
    fn walker_grips_are_the_midpoints_of_the_drawn_grips() {
        for [len, wid, h] in [[0.6, 0.55, 0.85], [0.66, 0.6, 0.93], [0.52, 0.5, 0.8]] {
            let parts = walker_parts(len, wid, h);
            assert_eq!(parts.len(), 13);
            let mut mids: Vec<[f64; 3]> = parts
                .iter()
                .filter(|p| p.kind == WalkerPartKind::Grip)
                .map(|p| [0, 1, 2].map(|i| (p.a[i] + p.b[i]) / 2.0))
                .collect();
            mids.sort_by(|a, b| b[1].total_cmp(&a[1]));
            let grips = walker_grips_local(len, wid, h);
            for (g, m) in grips.iter().zip(&mids) {
                for i in 0..3 {
                    assert!((g[i] - m[i]).abs() < 1e-12, "{g:?} vs {m:?}");
                }
            }
            assert!(grips[0][0] < 0.0 && grips[0][1] > 0.0 && grips[1][1] < 0.0);
            assert_eq!(grips[0][2], h);
        }
    }

    /// `walker_grips` (world) is `walker_grips_local` in the item's frame.
    #[test]
    fn walker_grips_follow_position_and_yaw() {
        let w = item(FurnitureKind::Walker, [0.6, 0.55, 0.85]);
        let yaw = 0.7_f32;
        let world = walker_grips(&w, [2.85, 1.15], yaw);
        let local = walker_grips_local(0.6_f32 as f64, 0.55_f32 as f64, 0.85_f32 as f64);
        let (c, s) = ((yaw as f64).cos(), (yaw as f64).sin());
        for (p, q) in world.iter().zip(local) {
            let x = 2.85_f32 as f64 + c * q[0] - s * q[1];
            let y = 1.15_f32 as f64 + s * q[0] + c * q[1];
            assert!((p.x - x).abs() < 1e-12 && (p.y - y).abs() < 1e-12 && (p.z - q[2]).abs() < 1e-12);
        }
    }
}

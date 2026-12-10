//! The radiometric renderer of `render`, for any lens (`lens::Lens`) under
//! any set of point emitters: the robot's head camera lit by the D435's
//! projector, or the ceiling camera lit by its LED array (then identical,
//! bit for bit, to the CPU reference `render::render_cpu`; tested below).
//!
//! Physics as in `render`: single-bounce direct illumination of Lambertian
//! surfaces, one shadow ray per sample and emitter, moonlight as a
//! directional source, the camera equation, majority class and mean range
//! per pixel.

use crate::geometry::{Ray, V3};
use crate::lens::Lens;
use crate::projector::IrProjector;
use crate::render::{Image, Pixel, Settings, MAX_RANGE_M, SHADOW_OFFSET_M};
use crate::scene::{Class, Scene};
use crate::sensor::SensorParams;
use crate::sources::{LedArray, Moon};
use rayon::prelude::*;

/// A point light source.
pub trait Emitter: Sync {
    fn position(&self) -> V3;
    /// Irradiance on a surface at `p` with unit normal `n`, no occlusion, W/m².
    fn irradiance(&self, p: V3, n: V3) -> f64;
}

impl Emitter for LedArray {
    fn position(&self) -> V3 {
        self.position
    }
    fn irradiance(&self, p: V3, n: V3) -> f64 {
        LedArray::irradiance(self, p, n)
    }
}

impl Emitter for IrProjector {
    fn position(&self) -> V3 {
        self.pose.position
    }
    fn irradiance(&self, p: V3, n: V3) -> f64 {
        IrProjector::irradiance(self, p, n)
    }
}

/// Irradiance from `e` at a surface point, zero if anything blocks the way.
fn lit(scene: &Scene, e: &dyn Emitter, p: V3, n: V3, origin: V3) -> f64 {
    let irr = e.irradiance(p, n);
    if irr <= 0.0 {
        return irr;
    }
    let to = e.position() - origin;
    let dist = to.norm();
    let shadow = Ray {
        o: origin,
        d: to * (1.0 / dist),
    };
    if scene.occluded(&shadow, dist - SHADOW_OFFSET_M) {
        0.0
    } else {
        irr
    }
}

fn moon_irradiance(scene: &Scene, moon: &Moon, origin: V3, n: V3) -> f64 {
    let e = moon.irradiance(n);
    let ray = Ray {
        o: origin,
        d: -moon.travel,
    };
    if e > 0.0 && !scene.occluded(&ray, MAX_RANGE_M) {
        e
    } else {
        0.0
    }
}

/// Render the expected signal, range and class of every pixel of `lens`.
pub fn render(
    scene: &Scene,
    lens: &dyn Lens,
    emitters: &[&dyn Emitter],
    moon: Option<Moon>,
    sensor: &SensorParams,
    s: &Settings,
) -> Image {
    let (w, h) = lens.size();
    let (w, h) = (w as usize, h as usize);
    let n = s.samples_per_axis.max(1);
    let samples = (n * n) as f64;
    let pitch = lens.pixel_pitch_m();
    let to_e = sensor.responsivity_e_per_w() * pitch * pitch / samples;
    let origin_cam = lens.position();
    let mut px = vec![Pixel::default(); w * h];
    px.par_chunks_mut(w).enumerate().for_each(|(j, row)| {
        for (i, out) in row.iter_mut().enumerate() {
            let (mut led, mut moonlit) = (0.0, 0.0);
            let mut count = [0u32; Class::ALL.len()];
            let mut range = [0f64; Class::ALL.len()];
            for b in 0..n {
                for a in 0..n {
                    let u = i as f64 + (a as f64 + 0.5) / n as f64;
                    let v = j as f64 + (b as f64 + 0.5) / n as f64;
                    let ray = Ray {
                        o: origin_cam,
                        d: lens.ray_dir(u, v),
                    };
                    let Some(hit) = scene.intersect(&ray, MAX_RANGE_M) else {
                        count[Class::None as usize] += 1;
                        continue;
                    };
                    let origin = hit.p - ray.d * SHADOW_OFFSET_M;
                    let mut e = 0.0;
                    for em in emitters {
                        e += lit(scene, *em, hit.p, hit.n, origin);
                    }
                    let e_moon = moon.map_or(0.0, |m| moon_irradiance(scene, &m, origin, hit.n));
                    let k = hit.rho * s.rel_illum.factor(lens.field_angle(ray.d));
                    led += k * e;
                    moonlit += k * e_moon;
                    count[hit.class as usize] += 1;
                    range[hit.class as usize] += hit.t;
                }
            }
            let best = (0..count.len())
                .filter(|&c| count[c] > 0)
                .max_by(|&x, &y| {
                    let (rx, ry) = (range[x] / count[x] as f64, range[y] / count[y] as f64);
                    count[x].cmp(&count[y]).then(ry.total_cmp(&rx))
                })
                .unwrap_or(0);
            *out = Pixel {
                signal_e: ((led + moonlit) * to_e) as f32,
                moon_e: (moonlit * to_e) as f32,
                range_m: (range[best] / count[best].max(1) as f64) as f32,
                class: best as u8,
            };
        }
    });
    Image { width: w, height: h, px }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{Fisheye, RelIllum};
    use crate::geometry::Shape;
    use crate::render::{self, Lights};
    use crate::scene::{Material, Object, Prim};

    fn room() -> Scene {
        let floor = Object::new(
            Class::Floor,
            vec![Prim::new(
                Shape::HPlane {
                    z: 0.0,
                    polygons: vec![vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]]],
                },
                Material::OakFloor,
            )],
        );
        let block = Object::new(
            Class::Furniture,
            vec![Prim::new(
                Shape::Box {
                    c: V3::new(0.3, 0.2, 0.4),
                    half: V3::new(0.3, 0.2, 0.4),
                    yaw: 0.3,
                },
                Material::DarkFurniture,
            )],
        );
        Scene {
            objects: vec![floor, block],
        }
    }

    /// The ceiling camera under its LEDs and the moon: the same image as the
    /// CPU reference `render::render_cpu`, bit for bit, so the two renderers
    /// cannot drift (whatever backend `render::render` is set to).
    #[test]
    fn matches_the_ceiling_renderer_exactly() {
        let scene = room();
        let pos = V3::new(2.0, -1.5, 2.4);
        let axis = V3::new(-0.6, 0.5, -0.6);
        let cam = Fisheye::matching_hfov(64, 36, 102.0, pos, axis);
        let lights = Lights {
            led: LedArray::ceiling_node(pos, axis),
            moon: Some(Moon::full_moon_south()),
        };
        let sensor = SensorParams::imx708_night();
        let s = Settings {
            samples_per_axis: 2,
            rel_illum: RelIllum::Cos4,
        };
        let a = render::render_cpu(&scene, &cam, &lights, &sensor, &s);
        let b = super::render(&scene, &cam, &[&lights.led], lights.moon, &sensor, &s);
        for (p, q) in a.px.iter().zip(&b.px) {
            assert_eq!(p.signal_e.to_bits(), q.signal_e.to_bits());
            assert_eq!(p.moon_e.to_bits(), q.moon_e.to_bits());
            assert_eq!(p.range_m.to_bits(), q.range_m.to_bits());
            assert_eq!(p.class, q.class);
        }
    }
}

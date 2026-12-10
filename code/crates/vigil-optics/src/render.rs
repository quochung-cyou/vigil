//! Ray casting with direct illumination only.
//!
//! Each output (binned) pixel is sampled by S × S rays on a regular grid; at
//! the default 4 × 4 these are exactly the centres of the 16 native IMX708
//! pixels it bins. For every sample: the nearest surface, a shadow ray to the
//! LED (and one towards the moon), then the camera equation (`sensor`). The
//! pixel's signal is the mean over its samples times the binned pixel area.
//! Depth and class come from the samples' majority class: its class id, and
//! the mean range of those samples.

use crate::camera::{Fisheye, RelIllum};
use crate::geometry::{Ray, V3};
use crate::scene::{Class, Scene};
use crate::sensor::SensorParams;
use crate::sources::{LedArray, Moon};
use rayon::prelude::*;

/// Rays farther than this hit nothing, m.
pub const MAX_RANGE_M: f64 = 100.0;
/// Shadow rays start this far before the surface along the ray that found
/// it (towards the viewer), m: a point that ray already crossed with nothing
/// in the way, so a shadow ray never starts inside geometry. (An offset along
/// the normal does, beside a garment edge seen at grazing incidence: the
/// packed humans, whose layers sit within a millimetre, showed it.)
pub const SHADOW_OFFSET_M: f64 = 1e-4;

/// The light sources of a frame.
#[derive(Clone, Copy, Debug)]
pub struct Lights {
    pub led: LedArray,
    pub moon: Option<Moon>,
}

/// Rendering choices.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Samples per pixel per axis (4 = one per native pixel at 4 × 4 binning).
    pub samples_per_axis: u32,
    pub rel_illum: RelIllum,
}

/// One output pixel.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pixel {
    /// Expected (noise-free) signal electrons of the binned pixel.
    pub signal_e: f32,
    /// The part of `signal_e` due to moonlight.
    pub moon_e: f32,
    /// Range from the camera centre to the surface, m; 0 = no surface.
    pub range_m: f32,
    /// `Class` id.
    pub class: u8,
}

/// A rendered frame, row-major.
#[derive(Clone, Debug)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub px: Vec<Pixel>,
}

/// Sample result: (LED electrons, moon electrons) per unit pixel area, range, class.
fn sample(
    scene: &Scene,
    cam: &Fisheye,
    lights: &Lights,
    s: &Settings,
    u: f64,
    v: f64,
) -> (f64, f64, f64, Class) {
    let ray = Ray {
        o: cam.position,
        d: cam.ray_dir(u, v),
    };
    let Some(h) = scene.intersect(&ray, MAX_RANGE_M) else {
        return (0.0, 0.0, 0.0, Class::None);
    };
    let origin = h.p - ray.d * SHADOW_OFFSET_M;
    let mut e_led = lights.led.irradiance(h.p, h.n);
    if e_led > 0.0 {
        let to_led = lights.led.position - origin;
        let dist = to_led.norm();
        let shadow = Ray {
            o: origin,
            d: to_led * (1.0 / dist),
        };
        if scene.occluded(&shadow, dist - SHADOW_OFFSET_M) {
            e_led = 0.0;
        }
    }
    let e_moon = lights
        .moon
        .map_or(0.0, |m| moon_irradiance(scene, &m, origin, h.n));
    let k = h.rho * s.rel_illum.factor(cam.field_angle(ray.d));
    (k * e_led, k * e_moon, h.t, h.class)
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

/// Render the expected signal, range and class of every pixel, on the
/// backend this process uses (`backend`): the CPU reference below, or the
/// GPU (`gpu`), which computes the same values in f64.
pub fn render(
    scene: &Scene,
    cam: &Fisheye,
    lights: &Lights,
    sensor: &SensorParams,
    s: &Settings,
) -> Image {
    match crate::backend::get() {
        crate::backend::Backend::Cpu => render_cpu(scene, cam, lights, sensor, s),
        crate::backend::Backend::Gpu => render_gpu(&[Job {
            scene,
            cam,
            lights,
            sensor,
            settings: s,
        }])
        .pop()
        .expect("one job, one image"),
    }
}

/// One camera's render arguments, for `render_many`.
#[derive(Clone, Copy)]
pub struct Job<'a> {
    pub scene: &'a Scene,
    pub cam: &'a Fisheye,
    pub lights: &'a Lights,
    pub sensor: &'a SensorParams,
    pub settings: &'a Settings,
}

/// Render many cameras (one per apartment, each with its own scene): on the
/// GPU in one dispatch, on the CPU one after the other. Images in job order.
pub fn render_many(jobs: &[Job]) -> Vec<Image> {
    match crate::backend::get() {
        crate::backend::Backend::Cpu => jobs
            .iter()
            .map(|j| render_cpu(j.scene, j.cam, j.lights, j.sensor, j.settings))
            .collect(),
        crate::backend::Backend::Gpu => render_gpu(jobs),
    }
}

#[cfg(feature = "gpu")]
fn render_gpu(jobs: &[Job]) -> Vec<Image> {
    let gpu = crate::gpu::context()
        .unwrap_or_else(|e| panic!("vigil-optics: the GPU backend is selected (VIGIL_OPTICS_BACKEND=gpu) but cannot run: {e}"));
    let jobs: Vec<crate::gpu::Job> = jobs
        .iter()
        .map(|j| crate::gpu::Job {
            scene: j.scene,
            cam: j.cam,
            lights: j.lights,
            sensor: j.sensor,
            settings: j.settings,
        })
        .collect();
    gpu.render_batch(&jobs)
        .unwrap_or_else(|e| panic!("vigil-optics: GPU render failed: {e}"))
}

#[cfg(not(feature = "gpu"))]
fn render_gpu(_: &[Job]) -> Vec<Image> {
    panic!("vigil-optics: the GPU backend is selected but this build has no `gpu` feature")
}

/// The CPU reference renderer.
pub fn render_cpu(
    scene: &Scene,
    cam: &Fisheye,
    lights: &Lights,
    sensor: &SensorParams,
    s: &Settings,
) -> Image {
    let (w, h) = (cam.width as usize, cam.height as usize);
    let n = s.samples_per_axis.max(1);
    let samples = (n * n) as f64;
    let pitch = cam.pixel_pitch_m();
    // e⁻ per (W/m² of ρ·E·RI), for the binned pixel, averaged over samples.
    let to_e = sensor.responsivity_e_per_w() * pitch * pitch / samples;
    let mut px = vec![Pixel::default(); w * h];
    px.par_chunks_mut(w).enumerate().for_each(|(j, row)| {
        for (i, out) in row.iter_mut().enumerate() {
            let (mut led, mut moon) = (0.0, 0.0);
            let mut count = [0u32; Class::ALL.len()];
            let mut range = [0f64; Class::ALL.len()];
            for b in 0..n {
                for a in 0..n {
                    let u = i as f64 + (a as f64 + 0.5) / n as f64;
                    let v = j as f64 + (b as f64 + 0.5) / n as f64;
                    let (el, em, t, c) = sample(scene, cam, lights, s, u, v);
                    led += el;
                    moon += em;
                    count[c as usize] += 1;
                    range[c as usize] += t;
                }
            }
            // Majority class; ties go to the nearer surface.
            let best = (0..count.len())
                .filter(|&c| count[c] > 0)
                .max_by(|&x, &y| {
                    let (rx, ry) = (range[x] / count[x] as f64, range[y] / count[y] as f64);
                    count[x].cmp(&count[y]).then(ry.total_cmp(&rx))
                })
                .unwrap_or(0);
            *out = Pixel {
                signal_e: ((led + moon) * to_e) as f32,
                moon_e: (moon * to_e) as f32,
                range_m: (range[best] / count[best].max(1) as f64) as f32,
                class: best as u8,
            };
        }
    });
    Image {
        width: w,
        height: h,
        px,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Shape;
    use crate::scene::{Material, Object, Prim};

    const H: f64 = 2.4;

    /// A large oak floor seen by a camera at height H looking straight down,
    /// lit by the co-axial LED array.
    fn floor_setup(height: f64) -> (Scene, Fisheye, Lights) {
        let floor = Object::new(
            Class::Floor,
            vec![Prim::new(
                Shape::HPlane {
                    z: 0.0,
                    polygons: vec![vec![
                        [-50.0, -50.0],
                        [50.0, -50.0],
                        [50.0, 50.0],
                        [-50.0, 50.0],
                    ]],
                },
                Material::OakFloor,
            )],
        );
        let pos = V3::new(0.0, 0.0, height);
        let down = V3::new(0.0, 0.0, -1.0);
        let cam = Fisheye::matching_hfov(96, 54, 102.0, pos, down);
        let lights = Lights {
            led: LedArray::ceiling_node(pos, down),
            moon: None,
        };
        (
            Scene {
                objects: vec![floor],
            },
            cam,
            lights,
        )
    }

    fn settings(rel_illum: RelIllum) -> Settings {
        Settings {
            samples_per_axis: 1,
            rel_illum,
        }
    }

    /// Flat floor under a co-axial camera + LED: with φ the angle off the
    /// axis, the floor irradiance is E = I0·cos^m φ · cos³ φ / h² (cos α = cos φ,
    /// d = h / cos φ), and cos⁴ φ more is lost in the lens. Every pixel of the
    /// rendered floor must match this analytic value.
    #[test]
    fn rendered_floor_follows_inverse_square_and_cos3_falloff() {
        let sensor = SensorParams::imx708_night();
        let (scene, cam, lights) = floor_setup(H);
        let img = render(&scene, &cam, &lights, &sensor, &settings(RelIllum::Cos4));
        let pitch = cam.pixel_pitch_m();
        let k = sensor.responsivity_e_per_w() * pitch * pitch * Material::OakFloor.reflectance();
        let m = lights.led.m;
        let mut worst: f64 = 0.0;
        for j in 0..img.height {
            for i in 0..img.width {
                let phi = cam.field_angle(cam.ray_dir(i as f64 + 0.5, j as f64 + 0.5));
                let e = lights.led.i0_w_sr * phi.cos().powf(m) * phi.cos().powi(3) / (H * H);
                let expect = k * e * phi.cos().powi(4);
                let got = img.px[j * img.width + i].signal_e as f64;
                worst = worst.max((got / expect - 1.0).abs());
                assert_eq!(img.px[j * img.width + i].class, Class::Floor as u8);
            }
        }
        assert!(worst < 1e-5, "worst relative error {worst}");
    }

    /// Same view angle, half the height: four times the signal (the camera
    /// distance cancels for a Lambertian surface; only the LED's d² remains).
    #[test]
    fn halving_the_height_quadruples_the_signal() {
        let sensor = SensorParams::imx708_night();
        let s = settings(RelIllum::Cos4);
        let px = |height: f64| {
            let (scene, cam, lights) = floor_setup(height);
            render(&scene, &cam, &lights, &sensor, &s).px[27 * 96 + 48]
        };
        let (near, far) = (px(H / 2.0), px(H));
        let ratio = near.signal_e as f64 / far.signal_e as f64;
        assert!((ratio - 4.0).abs() < 1e-5, "ratio {ratio}");
        assert!(
            (far.range_m as f64 - H).abs() < 1e-3,
            "range {}",
            far.range_m
        );
    }

    /// With the LED moved 1 m off the camera, a plate at 1 m height throws a
    /// shadow the camera can see: x from 1 + (±0.2 − 1)·2.4/1.4 = −1.06 … −0.37.
    #[test]
    fn shadow_rays_darken_the_floor_behind_an_occluder() {
        let sensor = SensorParams::imx708_night();
        let (mut scene, cam, mut lights) = floor_setup(H);
        lights.led.position = V3::new(1.0, 0.0, H);
        scene.objects.push(Object::new(
            Class::Furniture,
            vec![Prim::new(
                Shape::Box {
                    c: V3::new(0.0, 0.0, 1.0),
                    half: V3::new(0.2, 0.2, 0.01),
                    yaw: 0.0,
                },
                Material::DarkFurniture,
            )],
        ));
        let img = render(&scene, &cam, &lights, &sensor, &settings(RelIllum::Cos4));
        let at = |x: f64| {
            let (u, v) = cam.project(V3::new(x, 0.0, 0.0) - cam.position).unwrap();
            img.px[v as usize * img.width + u as usize]
        };
        let (shadow, lit) = (at(-0.7), at(0.7));
        assert_eq!(shadow.class, Class::Floor as u8);
        assert_eq!(shadow.signal_e, 0.0);
        assert!(lit.signal_e > 0.0 && lit.class == Class::Floor as u8);
    }
}

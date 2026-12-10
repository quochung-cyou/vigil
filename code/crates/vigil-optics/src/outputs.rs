//! Files written per frame, and the `renders.json` manifest.
//!
//! - `ir_<t>.png`: the 10-bit raw frame shown as 8-bit grey with a display
//!   gamma of 1/2.2 (an ISP-like rendering for screens [D], not sensor physics).
//! - `depth_<t>.png`: 16-bit grey, range in millimetres (Euclidean distance
//!   from the lens centre along the pixel's ray), 0 = no surface.
//! - `seg_<t>.png`: 8-bit class id (`scene::Class`).
//! - `privacy_<t>.png`: the anonymised clip look. Only depth and class are
//!   used: surface normals from the depth map give a soft-blue shading,
//!   people are red, and no IR texture is kept. 8-bit palette colour.

use crate::camera::{Fisheye, RelIllum};
use crate::geometry::V3;
use crate::render::Image;
use crate::scene::{Class, Material};
use crate::sensor::{Exposure, Metering, SensorParams};
use crate::sources::{self, LedArray, Moon};
use serde::Serialize;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use vigil_contract::{CareEvent, EventKind, WorldFrame};

/// Display gamma for the 8-bit IR preview [D].
pub const DISPLAY_GAMMA: f64 = 2.2;

/// Write one PNG; `data` is row-major, 16-bit samples big-endian; `palette`
/// (RGB triples) is required for indexed colour.
pub fn write_png(
    path: &Path,
    width: usize,
    height: usize,
    color: png::ColorType,
    depth: png::BitDepth,
    palette: Option<&[u8]>,
    data: &[u8],
) -> std::io::Result<()> {
    write_png_with(
        path,
        width,
        height,
        color,
        depth,
        palette,
        data,
        png::Compression::High,
    )
}

/// `write_png` with a chosen compression (fast for intermediate frames).
#[allow(clippy::too_many_arguments)]
pub fn write_png_with(
    path: &Path,
    width: usize,
    height: usize,
    color: png::ColorType,
    depth: png::BitDepth,
    palette: Option<&[u8]>,
    data: &[u8],
    compression: png::Compression,
) -> std::io::Result<()> {
    let mut enc = png::Encoder::new(
        BufWriter::new(File::create(path)?),
        width as u32,
        height as u32,
    );
    enc.set_color(color);
    enc.set_depth(depth);
    if let Some(p) = palette {
        enc.set_palette(p.to_vec());
    }
    enc.set_compression(compression);
    let mut w = enc.write_header().map_err(std::io::Error::other)?;
    w.write_image_data(data).map_err(std::io::Error::other)?;
    w.finish().map_err(std::io::Error::other)
}

/// Raw codes to 8-bit display grey: 255 · (DN / full scale)^(1/γ).
pub fn tone_map(dn: &[u16], full_scale: f64) -> Vec<u8> {
    dn.iter()
        .map(|&d| (255.0 * (d as f64 / full_scale).powf(1.0 / DISPLAY_GAMMA)).round() as u8)
        .collect()
}

/// Range in millimetres as big-endian u16 bytes.
pub fn depth_mm_be(img: &Image) -> Vec<u8> {
    img.px
        .iter()
        .flat_map(|p| {
            ((p.range_m as f64 * 1000.0).round().clamp(0.0, 65535.0) as u16).to_be_bytes()
        })
        .collect()
}

/// Privacy palette [D]: scene soft blue, people red, empty view dark navy.
const SCENE_RGB: [f64; 3] = [120.0, 160.0, 230.0];
const PERSON_RGB: [f64; 3] = [235.0, 64.0, 52.0];
const VOID_RGB: [u8; 3] = [12, 18, 32];
/// Ranges over which the scene fades from full to half brightness, m [D].
const FADE_NEAR_M: f64 = 1.0;
const FADE_FAR_M: f64 = 6.0;
/// Shading levels kept in the 8-bit palette: index 0 = no surface, then the
/// scene's blues, then the people's reds (steps of ≈1.3 and ≈1.6 levels of
/// the brightest channel: invisible, and the file is about half the size).
const SCENE_LEVELS: usize = 160;
const PERSON_LEVELS: usize = 95;
/// Brightness ranges: scene (0.25 + 0.75·shade)·fade, people 0.35 + 0.65·shade.
const SCENE_K: [f64; 2] = [0.125, 1.0];
const PERSON_K: [f64; 2] = [0.35, 1.0];

/// The privacy palette as RGB triples (256 entries).
pub fn privacy_palette() -> Vec<u8> {
    let level = |rgb: [f64; 3], k: [f64; 2], n: usize, i: usize| {
        let k = k[0] + (k[1] - k[0]) * i as f64 / (n - 1) as f64;
        rgb.map(|c| (c * k).round().clamp(0.0, 255.0) as u8)
    };
    let mut p = VOID_RGB.to_vec();
    p.extend((0..SCENE_LEVELS).flat_map(|i| level(SCENE_RGB, SCENE_K, SCENE_LEVELS, i)));
    p.extend((0..PERSON_LEVELS).flat_map(|i| level(PERSON_RGB, PERSON_K, PERSON_LEVELS, i)));
    p
}

/// Palette index of brightness `k` in the range `r` with `n` levels from `first`.
fn index(k: f64, r: [f64; 2], n: usize, first: usize) -> u8 {
    let t = ((k - r[0]) / (r[1] - r[0])).clamp(0.0, 1.0);
    (first + (t * (n - 1) as f64).round() as usize) as u8
}

/// The anonymised view from depth and class only, as `privacy_palette` indices.
pub fn privacy_indexed(img: &Image, cam: &Fisheye) -> Vec<u8> {
    let (w, h) = (img.width, img.height);
    let point = |i: usize, j: usize| -> Option<V3> {
        let p = img.px[j * w + i];
        (p.class != Class::None as u8)
            .then(|| cam.position + cam.ray_dir(i as f64 + 0.5, j as f64 + 0.5) * p.range_m as f64)
    };
    // Tangent along one axis: the neighbour with the smaller depth step.
    let tangent = |c: V3, a: Option<V3>, b: Option<V3>| match (a, b) {
        (Some(a), Some(b)) if (a - c).norm() < (b - c).norm() => Some(c - a),
        (_, Some(b)) => Some(b - c),
        (Some(a), None) => Some(c - a),
        (None, None) => None,
    };
    let mut out = Vec::with_capacity(w * h);
    for j in 0..h {
        for i in 0..w {
            let Some(c) = point(i, j) else {
                out.push(0);
                continue;
            };
            let dir = cam.ray_dir(i as f64 + 0.5, j as f64 + 0.5);
            let left = if i > 0 { point(i - 1, j) } else { None };
            let right = if i + 1 < w { point(i + 1, j) } else { None };
            let up = if j > 0 { point(i, j - 1) } else { None };
            let down = if j + 1 < h { point(i, j + 1) } else { None };
            let shade = match (tangent(c, left, right), tangent(c, up, down)) {
                (Some(tx), Some(ty)) => {
                    let n = tx.cross(ty);
                    let len = n.norm();
                    if len > 0.0 {
                        (n.dot(dir) / len).abs()
                    } else {
                        0.5
                    }
                }
                _ => 0.5,
            };
            let p = img.px[j * w + i];
            let range = p.range_m as f64;
            let fade =
                1.0 - 0.5 * ((range - FADE_NEAR_M) / (FADE_FAR_M - FADE_NEAR_M)).clamp(0.0, 1.0);
            out.push(if p.class == Class::Person as u8 {
                let k = PERSON_K[0] + (1.0 - PERSON_K[0]) * shade;
                index(k, PERSON_K, PERSON_LEVELS, 1 + SCENE_LEVELS)
            } else {
                let k = (0.25 + 0.75 * shade) * fade;
                index(k, SCENE_K, SCENE_LEVELS, 1)
            });
        }
    }
    out
}

/// One row of the parameter table.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Param {
    pub name: String,
    pub symbol: String,
    pub value: f64,
    pub unit: String,
    /// Source label: [DS], [DS pending], [D], [M], [P].
    pub label: String,
    pub note: String,
}

fn param(name: &str, symbol: &str, value: f64, unit: &str, label: &str, note: &str) -> Param {
    Param {
        name: name.into(),
        symbol: symbol.into(),
        value,
        unit: unit.into(),
        label: label.into(),
        note: note.into(),
    }
}

/// Every number that shapes the image, with its label.
pub fn parameter_table(
    s: &SensorParams,
    led: &LedArray,
    cam: &Fisheye,
    moon: Option<&Moon>,
    ri: RelIllum,
    metering: Metering,
) -> Vec<Param> {
    let m = led.m;
    let mut v = vec![
        param("LED radiant intensity, per LED", "I0", sources::SFH4715AS_I0_W_SR, "W/sr", "[DS]", "SFH 4715AS typ. at IF = 1 A, tp = 10 ms"),
        param("LED count (co-located, one point source)", "n", sources::LED_COUNT as f64, "", "[D]", "brief: 4x SFH 4715AS at the camera"),
        param("LED half angle", "φ½", sources::SFH4715AS_HALF_ANGLE_DEG, "deg", "[DS]", "SFH 4715AS typ."),
        param("LED pattern exponent", "m", m, "", "[P]", "I(φ) = I0 cos^m φ with I(40°) = I0/2: m = ln ½ / ln cos 40°"),
        param("LED flux of the cos^m fit", "Φ", sources::cos_m_flux(sources::SFH4715AS_I0_W_SR, m), "W", "[P]", "2π I0/(m+1); datasheet 1.53 W typ. [DS]"),
        param("LED centroid wavelength", "λ", s.wavelength_m * 1e9, "nm", "[DS]", "peak 860 nm; centroid sets photon energy"),
        param("Exposure = LED pulse", "t_exp", s.exposure_s * 1e3, "ms", "[D]", "LEDs strobed only during exposure (PLAN §4.3)"),
        param("Lens transmission", "T", s.lens_transmission, "", "[D]", "brief"),
        param("f-number", "N", s.f_number, "", "[DS]", "Camera Module 3 Wide"),
        param(
            "Relative illumination at the horizontal edge (θ = 51°)",
            "RI(51°)",
            ri.factor(51f64.to_radians()),
            "",
            "[D]",
            &format!("law: {}; real lens curve [DS pending]", ri.name()),
        ),
        param("Native pixel pitch", "p", s.native_pitch_m * 1e6, "µm", "[DS]", "IMX708"),
        param("Binning per axis", "b", crate::camera::BINNING as f64, "", "[D]", "4608×2592 → 1152×648, 5.6 µm effective pixel"),
        param("Focal length in pixels", "f", cam.f_px, "px", "[D]", "equidistant r = f·θ matched to 102° HFOV [DS]; real distortion [DS pending]"),
        param("Quantum efficiency at 850 nm", "QE", s.qe, "", "[DS pending]", "BSI stacked pixels without NIR enhancement: typically 0.2–0.35; Bayer dyes ≈ transparent at 850 nm"),
        param("Read noise, native pixel", "σ_r", s.read_noise_e, "e⁻ rms", "[DS pending]", "modern BSI CMOS at high gain: 1–3 e⁻; binned ×4 (16 reads in quadrature)"),
        param("Full well, native pixel", "FW", s.full_well_e, "e⁻", "[DS pending]", "≈3000 e⁻/µm² BSI well density × 1.96 µm²; binned ×16"),
        param("Dark current, native pixel", "I_d", s.dark_e_per_s, "e⁻/s", "[DS pending]", "few e⁻/s at 25 °C, doubling every ~6–7 K; ~40 °C enclosure assumed"),
        param("ADC resolution", "bits", s.adc_bits as f64, "bit", "[DS]", "RAW10 output"),
        param("AE metered percentile", "q", s.ae_percentile, "", "[D]", "ideal converged AE on the current frame"),
        param("AE target", "", s.ae_target, "of full scale", "[D]", "gain ≥ 1× (full well → full scale); no analogue/digital split"),
        param(
            "AE metering ROI: nearest metered surface",
            "r_min",
            crate::sensor::ROI_MIN_RANGE_M,
            "m",
            "[D]",
            &format!("product decision; mode used: {}", metering.name()),
        ),
        param("Photon energy", "hc/λ", s.photon_energy_j(), "J", "[P]", ""),
        param("Display gamma (IR preview only)", "γ", DISPLAY_GAMMA, "", "[D]", "8-bit = 255 (DN/1023)^(1/γ)"),
        param(
            "People: rigged humans (assets/humans, LOD0)",
            "",
            vigil_body::rig::CharacterId::ALL.len() as f64,
            "characters",
            "[D]",
            "resident_female 1.58 m, resident_male 1.70 m, caregiver 1.66 m; same files and poses as the website",
        ),
    ];
    if let Some(moon) = moon {
        v.push(param(
            "Moonlight irradiance (normal to beam, in band)",
            "E_moon",
            moon.irradiance_w_m2,
            "W/m²",
            "[M]",
            "≈0.2 lx full moon ÷ 93 lm/W × 0.6 in 400–1000 nm × 0.8 glazing, treated as 850 nm",
        ));
        v.push(param(
            "Moon elevation",
            "",
            sources::MOON_ELEVATION_DEG,
            "deg",
            "[M]",
            "from due south, through the south window",
        ));
    }
    v
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialRow {
    pub name: String,
    pub nir_reflectance: f64,
    pub label: String,
    pub applies_to: String,
}

pub fn material_table() -> Vec<MaterialRow> {
    Material::ALL
        .iter()
        .map(|m| MaterialRow {
            name: m.name().into(),
            nir_reflectance: m.reflectance(),
            label: "[M]".into(),
            applies_to: m.applies_to().into(),
        })
        .collect()
}

#[derive(Clone, Debug, Serialize)]
pub struct ClassRow {
    pub id: u8,
    pub name: &'static str,
}

pub fn class_table() -> Vec<ClassRow> {
    Class::ALL
        .iter()
        .map(|&c| ClassRow {
            id: c as u8,
            name: c.name(),
        })
        .collect()
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Intrinsics {
    pub f_px: f64,
    pub cx: f64,
    pub cy: f64,
    pub mapping: &'static str,
    pub pixel_convention: &'static str,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraInfo {
    pub sensor_id: String,
    pub part: String,
    pub width_px: u32,
    pub height_px: u32,
    pub binning: u32,
    pub pixel_pitch_um: f64,
    pub intrinsics: Intrinsics,
    pub stated_fov_deg: [f64; 3],
    pub covered_fov_deg: [f64; 3],
    pub mount: [f64; 3],
    pub axis: [f64; 3],
    pub image_right: [f64; 3],
    pub image_down: [f64; 3],
    pub f_number: f64,
    pub relative_illumination: &'static str,
}

impl CameraInfo {
    pub fn new(cam: &Fisheye, sensor_id: &str, part: &str, ri: RelIllum) -> Self {
        let a = |v: V3| [v.x, v.y, v.z];
        CameraInfo {
            sensor_id: sensor_id.into(),
            part: part.into(),
            width_px: cam.width,
            height_px: cam.height,
            binning: crate::camera::BINNING,
            pixel_pitch_um: cam.pixel_pitch_m() * 1e6,
            intrinsics: Intrinsics {
                f_px: cam.f_px,
                cx: cam.cx,
                cy: cam.cy,
                mapping: "equidistant",
                pixel_convention: "r = f·θ from (cx, cy); pixel (i, j) has its centre at (i + 0.5, j + 0.5); x right, y down",
            },
            stated_fov_deg: crate::camera::FOV_DEG,
            covered_fov_deg: cam.covered_fov_deg(),
            mount: a(cam.position),
            axis: a(cam.axis),
            image_right: a(cam.right),
            image_down: a(cam.down),
            f_number: crate::camera::F_NUMBER,
            relative_illumination: ri.name(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Files {
    pub ir: String,
    pub depth: String,
    pub seg: String,
    pub privacy: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonTruth {
    pub id: String,
    pub role: String,
    pub posture: String,
    pub truth_state: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RobotTruth {
    pub mode: String,
    pub light: String,
    pub towing: Option<String>,
    /// The robot's own camera privacy shutter.
    pub shutter_open: bool,
}

/// A recorded care event.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventRef {
    pub t: f64,
    pub kind: String,
    pub severity: String,
    pub message: String,
}

impl EventRef {
    fn new(e: &CareEvent) -> Self {
        EventRef {
            t: e.t as f64,
            kind: format!("{:?}", e.kind),
            severity: format!("{:?}", e.severity),
            message: e.message.clone(),
        }
    }
}

/// "LyingOnFloor" → "lying on floor".
pub fn words(camel: &str) -> String {
    let mut s = String::new();
    for (i, c) in camel.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            s.push(' ');
        }
        s.extend(c.to_lowercase());
    }
    s
}

/// The same photons digitised under the other metering mode (only the gain differs).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OtherMetering {
    pub mode: &'static str,
    pub gain_x: f64,
    pub metered_p99_e: f64,
    pub person_mean_dn: Option<f64>,
}

impl OtherMetering {
    pub fn new(mode: Metering, img: &Image, exp: &Exposure) -> Self {
        OtherMetering {
            mode: mode.name(),
            gain_x: exp.gain_x,
            metered_p99_e: exp.metered_e,
            person_mean_dn: person_mean_dn(img, exp),
        }
    }
}

/// Mean raw code over person pixels.
pub fn person_mean_dn(img: &Image, exp: &Exposure) -> Option<f64> {
    let (sum, n) = img
        .px
        .iter()
        .zip(&exp.dn)
        .filter(|(p, _)| p.class == Class::Person as u8)
        .fold((0.0, 0usize), |(s, n), (_, &d)| (s + d as f64, n + 1));
    (n > 0).then(|| sum / n as f64)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameEntry {
    /// Requested time, s, and the time of the recorded frame used.
    pub t: f64,
    pub frame_t: f64,
    /// Built only from the recorded states and care events of this frame.
    pub caption: String,
    pub people: Vec<PersonTruth>,
    pub robot: RobotTruth,
    /// Latest care event at or before the frame, and the next one
    /// (state changes are skipped: the states are listed above).
    pub last_event: Option<EventRef>,
    pub next_event: Option<EventRef>,
    pub files: Files,
    /// Auto-exposure metering mode, and the share of pixels it metered.
    pub metering: &'static str,
    pub metering_fraction: f64,
    pub gain_dn_per_e: f64,
    pub gain_x: f64,
    /// The AE's metered 99th percentile, e⁻.
    pub metered_p99_e: f64,
    pub person_pixels: usize,
    /// Mean expected (noise-free) signal on person pixels, e⁻ per binned pixel.
    pub person_mean_signal_e: Option<f64>,
    pub person_mean_dn: Option<f64>,
    pub mean_signal_e: f64,
    /// Share of all signal electrons due to moonlight.
    pub moon_fraction: f64,
    /// Pixel count per class name.
    pub class_pixels: std::collections::BTreeMap<String, usize>,
    pub other_metering: Option<OtherMetering>,
    pub render_ms: f64,
}

impl FrameEntry {
    /// An entry for recorded `frame` (requested at `t`, s) with its truth
    /// and caption; statistics are filled in by `stats`.
    pub fn new(t: f64, frame: &WorldFrame, events: &[CareEvent], files: Files) -> Self {
        let people: Vec<PersonTruth> = frame
            .people
            .iter()
            .map(|p| PersonTruth {
                id: p.id.clone(),
                role: format!("{:?}", p.role),
                posture: format!("{:?}", p.posture),
                truth_state: format!("{:?}", p.truth_state),
            })
            .collect();
        let r = &frame.robot;
        let robot = RobotTruth {
            mode: format!("{:?}", r.mode),
            light: format!("{:?}", r.light),
            towing: r.towing.clone(),
            shutter_open: r.shutter_open,
        };
        let care = events.iter().filter(|e| e.kind != EventKind::StateChanged);
        let last_event = care
            .clone()
            .filter(|e| e.t <= frame.t)
            .max_by(|a, b| a.t.total_cmp(&b.t))
            .map(EventRef::new);
        let next_event = care
            .filter(|e| e.t > frame.t)
            .min_by(|a, b| a.t.total_cmp(&b.t))
            .map(EventRef::new);
        let mut parts: Vec<String> = people
            .iter()
            .map(|p| format!("{} {}", words(&p.role), words(&p.truth_state)))
            .collect();
        let mut rp = format!("robot {}", words(&robot.mode));
        if let Some(o) = &robot.towing {
            rp += &format!(", towing the {o}");
        }
        if robot.shutter_open {
            rp += ", robot camera open";
        }
        parts.push(rp);
        let mut caption = parts.join("; ");
        if let Some(e) = &last_event {
            caption += &format!(" (last event {:.1} s: {})", e.t, e.message);
        }
        FrameEntry {
            t,
            frame_t: frame.t as f64,
            caption,
            people,
            robot,
            last_event,
            next_event,
            files,
            metering: "",
            metering_fraction: 0.0,
            gain_dn_per_e: 0.0,
            gain_x: 0.0,
            metered_p99_e: 0.0,
            person_pixels: 0,
            person_mean_signal_e: None,
            person_mean_dn: None,
            mean_signal_e: 0.0,
            moon_fraction: 0.0,
            class_pixels: Default::default(),
            other_metering: None,
            render_ms: 0.0,
        }
    }

    /// Statistics of a rendered frame exposed with `metering` over `mask`.
    pub fn stats(&mut self, img: &Image, exp: &Exposure, metering: Metering, mask: &[bool]) {
        self.metering = metering.name();
        self.metering_fraction = mask.iter().filter(|&&m| m).count() as f64 / mask.len() as f64;
        let n = img.px.len() as f64;
        let person = Class::Person as u8;
        let (mut pe, mut pdn, mut pn) = (0.0, 0.0, 0usize);
        let (mut all, mut moon) = (0.0, 0.0);
        self.class_pixels = Class::ALL
            .iter()
            .map(|c| (c.name().to_string(), 0))
            .collect();
        for (p, &dn) in img.px.iter().zip(&exp.dn) {
            all += p.signal_e as f64;
            moon += p.moon_e as f64;
            if p.class == person {
                pe += p.signal_e as f64;
                pdn += dn as f64;
                pn += 1;
            }
            *self
                .class_pixels
                .get_mut(Class::ALL[p.class as usize].name())
                .expect("class") += 1;
        }
        self.person_pixels = pn;
        self.person_mean_signal_e = (pn > 0).then(|| pe / pn as f64);
        self.person_mean_dn = (pn > 0).then(|| pdn / pn as f64);
        self.mean_signal_e = all / n;
        self.moon_fraction = if all > 0.0 { moon / all } else { 0.0 };
        self.gain_dn_per_e = exp.gain_dn_per_e;
        self.gain_x = exp.gain_x;
        self.metered_p99_e = exp.metered_e;
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedInfo {
    pub part: String,
    pub count: u32,
    pub i0_w_sr_total: f64,
    pub cos_exponent: f64,
    pub position: [f64; 3],
    pub axis: [f64; 3],
    pub pulse_s: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub generator: String,
    pub recording: String,
    pub physics: Vec<String>,
    pub camera: CameraInfo,
    pub led: LedInfo,
    pub moon_irradiance_w_m2: Option<f64>,
    pub exposure_s: f64,
    pub metering: MeteringInfo,
    pub seed: u64,
    pub encoding: std::collections::BTreeMap<String, String>,
    pub classes: Vec<ClassRow>,
    pub materials: Vec<MaterialRow>,
    pub parameters: Vec<Param>,
    pub frames: Vec<FrameEntry>,
}

/// The auto-exposure metering used for every frame.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeteringInfo {
    pub mode: &'static str,
    /// Nearest metered surface, m (ROI mode only).
    pub min_range_m: Option<f64>,
    pub percentile: f64,
    pub target_of_full_scale: f64,
}

impl MeteringInfo {
    pub fn new(m: Metering, s: &SensorParams) -> Self {
        MeteringInfo {
            mode: m.name(),
            min_range_m: match m {
                Metering::Roi { min_range_m } => Some(min_range_m),
                Metering::Full => None,
            },
            percentile: s.ae_percentile,
            target_of_full_scale: s.ae_target,
        }
    }
}

/// How each file encodes its values.
pub fn encoding_notes() -> std::collections::BTreeMap<String, String> {
    [
        ("ir", "8-bit grey = 255·(DN/1023)^(1/2.2) of the simulated 10-bit raw frame"),
        ("depth", "16-bit grey, range in mm (Euclidean distance from the lens centre along the pixel ray), 0 = no surface"),
        ("seg", "8-bit class id, see classes"),
        ("privacy", "8-bit indexed colour (palette): depth-derived shading in 160 soft-blue levels, people in 95 red levels, index 0 = no surface (dark navy); no IR texture"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

/// Name prefixes of the per-frame files.
pub const FRAME_PREFIXES: [&str; 4] = ["ir_", "depth_", "seg_", "privacy_"];

/// Delete per-frame PNGs in `dir` left by earlier runs and not in `keep`, so
/// the folder matches renders.json. Only `<prefix><time>.png` names are
/// touched. Returns the removed names, sorted.
pub fn remove_stale_frames(dir: &Path, keep: &[String]) -> std::io::Result<Vec<String>> {
    let mut removed = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let is_frame = FRAME_PREFIXES.iter().any(|p| {
            name.strip_prefix(p)
                .and_then(|r| r.strip_suffix(".png"))
                .is_some_and(|t| t.parse::<f64>().is_ok())
        });
        if is_frame && !keep.contains(&name) {
            std::fs::remove_file(dir.join(&name))?;
            removed.push(name);
        }
    }
    removed.sort();
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Pixel;

    #[test]
    fn privacy_palette_covers_both_hues() {
        let p = privacy_palette();
        assert_eq!(p.len(), 3 * (1 + SCENE_LEVELS + PERSON_LEVELS));
        assert!(p.len() <= 3 * 256);
        assert_eq!(index(1.0, PERSON_K, PERSON_LEVELS, 1 + SCENE_LEVELS), 255);
        assert_eq!(index(0.0, SCENE_K, SCENE_LEVELS, 1), 1);
        // The brightest scene and person entries are the full palette colours.
        let at = |i: usize| [p[3 * i], p[3 * i + 1], p[3 * i + 2]];
        assert_eq!(at(SCENE_LEVELS), SCENE_RGB.map(|c| c as u8));
        assert_eq!(at(255), PERSON_RGB.map(|c| c as u8));
    }

    #[test]
    fn camel_case_states_read_as_words() {
        assert_eq!(words("LyingOnFloor"), "lying on floor");
        assert_eq!(words("Resident"), "resident");
    }

    #[test]
    fn only_stale_frame_files_are_removed() {
        let dir = std::env::temp_dir().join(format!("vigil-optics-stale-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in [
            "ir_30.png",
            "ir_100.png",
            "seg_137.5.png",
            "ir_x.png",
            "notes.txt",
        ] {
            std::fs::write(dir.join(f), b"").unwrap();
        }
        let removed = remove_stale_frames(&dir, &["ir_30.png".to_string()]).unwrap();
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(removed, vec!["ir_100.png", "seg_137.5.png"]);
        assert_eq!(left, vec!["ir_30.png", "ir_x.png", "notes.txt"]);
    }

    #[test]
    fn tone_map_end_points_and_gamma() {
        let v = tone_map(&[0, 1023, 256], 1023.0);
        assert_eq!(&v[..2], &[0, 255]);
        let mid = 255.0 * (256.0f64 / 1023.0).powf(1.0 / DISPLAY_GAMMA);
        assert_eq!(v[2], mid.round() as u8);
    }

    /// The depth file decodes back to millimetres of range.
    #[test]
    fn depth_png_round_trip_in_millimetres() {
        let ranges = [0.0f32, 0.5, 2.3456, 6.0, 65.0];
        let img = Image {
            width: ranges.len(),
            height: 1,
            px: ranges
                .iter()
                .map(|&r| Pixel {
                    range_m: r,
                    ..Default::default()
                })
                .collect(),
        };
        let path =
            std::env::temp_dir().join(format!("vigil-optics-depth-{}.png", std::process::id()));
        let bytes = depth_mm_be(&img);
        write_png(
            &path,
            img.width,
            1,
            png::ColorType::Grayscale,
            png::BitDepth::Sixteen,
            None,
            &bytes,
        )
        .unwrap();
        let file = std::io::BufReader::new(File::open(&path).unwrap());
        let mut reader = png::Decoder::new(file).read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(info.bit_depth, png::BitDepth::Sixteen);
        let mm: Vec<u16> = buf
            .chunks(2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(mm, vec![0, 500, 2346, 6000, 65000]);
    }
}

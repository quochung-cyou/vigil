//! Display-ready RGB for the video channels. Lossy video cannot carry class
//! ids or millimetres, so depth, segmentation and privacy are encoded as the
//! colours the website shows; the palettes are written to stream.json.
//! IR stays the tone-mapped grey of the stills.

use crate::outputs;
use crate::render::Image;
use crate::scene::Class;

/// Segmentation colours by class name (the website's SEG_COLORS) [D].
pub const SEG_COLORS: [(&str, [u8; 3]); 8] = [
    ("none", [10, 10, 12]),
    ("floor", [58, 49, 39]),
    ("wall", [40, 42, 50]),
    ("bed", [111, 91, 214]),
    ("furniture", [75, 79, 99]),
    ("person", [255, 93, 93]),
    ("robot", [255, 179, 71]),
    ("walker", [87, 209, 201]),
];
/// Colour of a class the table does not name.
pub const SEG_UNKNOWN: [u8; 3] = [128, 128, 128];

/// Depth ramp, near → far (the website's depth ramp) [D]; no surface is DEPTH_NONE.
pub const DEPTH_RAMP: [[u8; 3]; 4] = [
    [255, 196, 110],
    [240, 110, 120],
    [150, 100, 230],
    [40, 70, 160],
];
pub const DEPTH_NONE: [u8; 3] = [8, 8, 12];

/// Colour of a class id.
pub fn seg_color(class: u8) -> [u8; 3] {
    let name = Class::ALL
        .iter()
        .find(|&&c| c as u8 == class)
        .map(|c| c.name());
    name.and_then(|n| SEG_COLORS.iter().find(|(k, _)| *k == n).map(|(_, c)| *c))
        .unwrap_or(SEG_UNKNOWN)
}

/// Ramp colour at k ∈ [0, 1] (clamped), linear between stops.
pub fn ramp(k: f64) -> [u8; 3] {
    let x = k.clamp(0.0, 0.9999) * (DEPTH_RAMP.len() - 1) as f64;
    let i = x.floor() as usize;
    let f = x - i as f64;
    let (a, b) = (DEPTH_RAMP[i], DEPTH_RAMP[(i + 1).min(DEPTH_RAMP.len() - 1)]);
    [0, 1, 2].map(|c| (a[c] as f64 + (b[c] as f64 - a[c] as f64) * f).round() as u8)
}

/// Segmentation as RGB bytes.
pub fn seg_rgb(img: &Image) -> Vec<u8> {
    img.px.iter().flat_map(|p| seg_color(p.class)).collect()
}

/// Depth as RGB bytes on a fixed range [0, max_m] (fixed for the whole
/// stream, so colours do not flicker from frame to frame).
pub fn depth_rgb(img: &Image, max_m: f64) -> Vec<u8> {
    img.px
        .iter()
        .flat_map(|p| {
            if p.range_m <= 0.0 {
                DEPTH_NONE
            } else {
                ramp(p.range_m as f64 / max_m)
            }
        })
        .collect()
}

/// Privacy view as RGB bytes (the stills' indexed palette, expanded).
pub fn privacy_rgb(img: &Image, cam: &crate::camera::Fisheye) -> Vec<u8> {
    let palette = outputs::privacy_palette();
    outputs::privacy_indexed(img, cam)
        .into_iter()
        .flat_map(|i| {
            let k = i as usize * 3;
            [palette[k], palette[k + 1], palette[k + 2]]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Pixel;

    fn img(px: Vec<Pixel>) -> Image {
        Image {
            width: px.len(),
            height: 1,
            px,
        }
    }

    #[test]
    fn every_class_has_a_named_colour() {
        for c in Class::ALL {
            assert_ne!(seg_color(c as u8), SEG_UNKNOWN, "{}", c.name());
        }
        assert_eq!(seg_color(250), SEG_UNKNOWN);
    }

    #[test]
    fn ramp_runs_near_to_far_and_clamps() {
        assert_eq!(ramp(0.0), DEPTH_RAMP[0]);
        assert_eq!(ramp(-1.0), DEPTH_RAMP[0]);
        let far = ramp(1.0);
        for c in 0..3 {
            assert!((far[c] as i32 - DEPTH_RAMP[3][c] as i32).abs() <= 1);
        }
    }

    #[test]
    fn depth_marks_no_surface_and_uses_the_fixed_range() {
        let px = |range_m| Pixel {
            range_m,
            ..Pixel::default()
        };
        let rgb = depth_rgb(&img(vec![px(0.0), px(0.0001), px(6.0)]), 6.0);
        assert_eq!(&rgb[0..3], &DEPTH_NONE);
        assert_eq!(&rgb[3..6], &DEPTH_RAMP[0]);
        assert_eq!(rgb.len(), 9);
    }
}

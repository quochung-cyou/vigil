//! A labelled dataset split on disk, read by perception/dataset.py:
//!
//! ```text
//! <dir>/<split>/images.u8    N × 180 × 320   8-bit IR, what the camera delivers
//! <dir>/<split>/seg.u8       N × 180 × 320   model segmentation class per pixel
//! <dir>/<split>/posture.u8   N × 180 × 320   posture index on person pixels, 255 elsewhere
//! <dir>/<split>/instance.u8  N × 180 × 320   person index (meta.jsonl order) on person pixels, 255 elsewhere
//! <dir>/<split>/depth.u16    N × 180 × 320   range along the pixel's ray, mm (0: no surface), little endian
//! <dir>/<split>/keypoints.f32 N × 3 × 14 × 3  [u, v, visibility] per person and joint, little endian
//! <dir>/<split>/meta.jsonl   one line per frame: people (role, posture, state), layout, variation
//!                            (and the install draw, with `--install rv1`)
//! ```
//!
//! `instance.u8` and `depth.u16` were added for VigilNet v2 (depth head,
//! person separation); datasets written before them have neither.

use crate::labels::Labels;
use crate::sampler::{InstallMeta, Sample};
use serde::Serialize;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

pub struct SplitWriter {
    pub dir: PathBuf,
    images: BufWriter<File>,
    seg: BufWriter<File>,
    posture: BufWriter<File>,
    instance: BufWriter<File>,
    depth: BufWriter<File>,
    keypoints: BufWriter<File>,
    meta: BufWriter<File>,
    pub count: usize,
}

#[derive(Serialize)]
struct MetaPerson<'a> {
    id: &'a str,
    role: String,
    posture: String,
    state: String,
    position: [f32; 2],
}

#[derive(Serialize)]
struct Meta<'a> {
    i: usize,
    layout: &'a str,
    people: Vec<MetaPerson<'a>>,
    robot: [f32; 2],
    walker: [f32; 2],
    /// The walker's heading, rad (written since M2's data; earlier datasets have none).
    walker_yaw: f32,
    /// How a V2 draw placed the walker (sampler::WalkerDraw::V2); absent for V1.
    #[serde(skip_serializing_if = "Option::is_none")]
    walker_draw: Option<&'a str>,
    led_scale: f64,
    moon: bool,
    /// The bathroom door's leaf angle (none: no door state in the frame).
    #[serde(skip_serializing_if = "Option::is_none")]
    door_rad: Option<f32>,
    /// The leaf was turned to a random angle (`--door-random`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    door_random: bool,
    /// Random angles refused because the leaf met someone, and whether
    /// every try did (the residents' door kept; sampler::sample_with_door_random).
    #[serde(skip_serializing_if = "is_zero")]
    door_redraws: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    door_gave_up: bool,
    /// Scenes refused before this one because the residents' door met
    /// someone (sampler::sample).
    #[serde(skip_serializing_if = "is_zero")]
    scene_redraws: u32,
    /// The frame's install draw (`--install rv1`; sampler::install_meta);
    /// absent with today's (v1), so a v1 row is as it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    install: Option<InstallMeta>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl SplitWriter {
    pub fn create(root: &Path, split: &str) -> Result<Self, String> {
        let dir = root.join(split);
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let open = |name: &str| -> Result<BufWriter<File>, String> {
            let p = dir.join(name);
            File::create(&p)
                .map(BufWriter::new)
                .map_err(|e| format!("{}: {e}", p.display()))
        };
        Ok(SplitWriter {
            images: open("images.u8")?,
            seg: open("seg.u8")?,
            posture: open("posture.u8")?,
            instance: open("instance.u8")?,
            depth: open("depth.u16")?,
            keypoints: open("keypoints.f32")?,
            meta: open("meta.jsonl")?,
            dir,
            count: 0,
        })
    }

    pub fn write(
        &mut self,
        pixels: &[u8],
        labels: &Labels,
        sample: &Sample,
        layout_name: &str,
    ) -> Result<(), String> {
        self.write_tagged(pixels, labels, sample, layout_name, None)
    }

    /// `write`, with the frame's install draw (`--install rv1`) as its
    /// meta.jsonl row's last field, `install`.
    pub fn write_installed(&mut self, pixels: &[u8], labels: &Labels, sample: &Sample, layout_name: &str, install: InstallMeta) -> Result<(), String> {
        self.write_row(pixels, labels, sample, layout_name, Some(install), None)
    }

    /// `write`, with the fields of `tag` (a JSON object, e.g. the pose a
    /// scene was drawn for) added to the frame's meta.jsonl row.
    pub fn write_tagged(
        &mut self,
        pixels: &[u8],
        labels: &Labels,
        sample: &Sample,
        layout_name: &str,
        tag: Option<&serde_json::Value>,
    ) -> Result<(), String> {
        self.write_row(pixels, labels, sample, layout_name, None, tag)
    }

    fn write_row(
        &mut self,
        pixels: &[u8],
        labels: &Labels,
        sample: &Sample,
        layout_name: &str,
        install: Option<InstallMeta>,
        tag: Option<&serde_json::Value>,
    ) -> Result<(), String> {
        let e = |x: std::io::Error| x.to_string();
        self.images.write_all(pixels).map_err(e)?;
        self.seg.write_all(&labels.seg).map_err(e)?;
        self.posture.write_all(&labels.posture).map_err(e)?;
        self.instance.write_all(&labels.instance).map_err(e)?;
        for d in &labels.depth_mm {
            self.depth.write_all(&d.to_le_bytes()).map_err(e)?;
        }
        for person in &labels.keypoints {
            for joint in person {
                for v in joint {
                    self.keypoints.write_all(&v.to_le_bytes()).map_err(e)?;
                }
            }
        }
        let people = sample
            .frame
            .people
            .iter()
            .zip(&sample.postures)
            .map(|(p, q)| MetaPerson {
                id: &p.id,
                role: format!("{:?}", p.role),
                posture: format!("{q:?}"),
                state: format!("{:?}", p.truth_state),
                position: p.position,
            })
            .collect();
        let meta = Meta {
            i: self.count,
            layout: layout_name,
            people,
            robot: sample.frame.robot.position,
            walker: sample
                .frame
                .objects
                .first()
                .map_or([0.0; 2], |o| o.position),
            walker_yaw: sample.frame.objects.first().map_or(0.0, |o| o.yaw_rad),
            walker_draw: sample.walker_draw.as_deref(),
            led_scale: sample.variation.led_scale,
            moon: sample.variation.moon,
            door_rad: sample.frame.doors.iter().find(|d| d.id == vigil_world::apartment::BATH_DOOR_ID).map(|d| d.open_rad),
            door_random: sample.door_random,
            door_redraws: sample.door_redraws,
            door_gave_up: sample.door_gave_up,
            scene_redraws: sample.scene_redraws,
            install,
        };
        match tag {
            None => serde_json::to_writer(&mut self.meta, &meta).map_err(|x| x.to_string())?,
            Some(t) => {
                let serde_json::Value::Object(t) = t else { return Err("a meta tag is a JSON object".into()) };
                let mut row = serde_json::to_value(&meta).map_err(|x| x.to_string())?;
                let serde_json::Value::Object(r) = &mut row else { unreachable!("Meta is a struct") };
                for (k, v) in t {
                    if r.contains_key(k) {
                        return Err(format!("meta tag {k} would overwrite a meta.jsonl field"));
                    }
                    r.insert(k.clone(), v.clone());
                }
                serde_json::to_writer(&mut self.meta, &row).map_err(|x| x.to_string())?
            }
        }
        self.meta.write_all(b"\n").map_err(e)?;
        self.count += 1;
        Ok(())
    }

    pub fn finish(mut self) -> Result<usize, String> {
        for w in [
            &mut self.images,
            &mut self.seg,
            &mut self.posture,
            &mut self.instance,
            &mut self.depth,
            &mut self.keypoints,
            &mut self.meta,
        ] {
            w.flush().map_err(|e| e.to_string())?;
        }
        Ok(self.count)
    }
}

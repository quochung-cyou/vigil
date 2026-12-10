//! `vigil-pointcloud/1`: measured 3D points from any depth sensor (the
//! robot's RealSense D435, the ceiling node's depth estimate), frame by
//! frame, as a manifest (`<name>.json`, this module's types) beside a binary
//! payload (`<name>.bin`).
//!
//! The payload is every frame's points back to back, one 8-byte
//! little-endian record per point ([`PointRecord`]): x, y, z as i16 steps of
//! `unitM` from `origin` (world frame), a class byte (an index into
//! `classNames`) and an intensity byte (the sensor's own return, described
//! by `intensity`). At 1 mm, i16 covers ±32.7 m around the origin: an
//! apartment or a wing.
//!
//! Classes are what the product segmented, never the simulator's truth.

use crate::P3;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Format name written in every manifest.
pub const POINT_CLOUD_FORMAT: &str = "vigil-pointcloud/1";
/// Bytes per point in the payload.
pub const POINT_RECORD_BYTES: usize = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PointCloudManifest {
    /// [`POINT_CLOUD_FORMAT`].
    pub format: String,
    /// The measuring sensor's `SensorSpec.id` ("robot-depth", ...).
    pub sensor_id: String,
    /// Its part ("Intel RealSense D435").
    pub sensor_part: String,
    /// Who measured and who segmented the points.
    pub source: String,
    /// `Recording.meta.id` the frames belong to.
    pub recording: String,
    /// sha256 of the recording file they were made from.
    pub recording_sha256: String,
    /// File name of the payload, next to the manifest.
    pub payload: String,
    pub payload_sha256: String,
    #[ts(type = "number")]
    pub payload_bytes: u64,
    /// Quantisation step, metres.
    pub unit_m: f32,
    /// World-frame origin of the quantised coordinates.
    pub origin: P3,
    /// Index = a record's class byte.
    pub class_names: Vec<String>,
    /// What a record's intensity byte is.
    pub intensity: String,
    pub frames: Vec<PointCloudFrame>,
}

/// One sensor frame's points: records `offset .. offset + count`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PointCloudFrame {
    /// Recording time, s.
    pub t: f32,
    pub offset: u32,
    pub count: u32,
    /// Where the points were measured from, world frame.
    pub sensor_position: P3,
    /// The sensor's optical axis (unit), world frame.
    pub sensor_axis: P3,
}

/// One point as stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointRecord {
    pub q: [i16; 3],
    pub class: u8,
    pub intensity: u8,
}

impl PointRecord {
    /// The record of world point `p`, or `None` outside the i16 range.
    pub fn quantise(p: P3, origin: P3, unit_m: f32, class: u8, intensity: u8) -> Option<Self> {
        let mut q = [0i16; 3];
        for k in 0..3 {
            let s = ((p[k] - origin[k]) / unit_m).round();
            if !(i16::MIN as f32..=i16::MAX as f32).contains(&s) {
                return None;
            }
            q[k] = s as i16;
        }
        Some(PointRecord { q, class, intensity })
    }

    /// World coordinates.
    pub fn world(&self, origin: P3, unit_m: f32) -> P3 {
        [
            origin[0] + self.q[0] as f32 * unit_m,
            origin[1] + self.q[1] as f32 * unit_m,
            origin[2] + self.q[2] as f32 * unit_m,
        ]
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        for v in self.q {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.push(self.class);
        out.push(self.intensity);
    }

    /// The record in `b` (exactly [`POINT_RECORD_BYTES`] bytes).
    pub fn decode(b: &[u8]) -> Option<Self> {
        if b.len() != POINT_RECORD_BYTES {
            return None;
        }
        let i = |k: usize| i16::from_le_bytes([b[2 * k], b[2 * k + 1]]);
        Some(PointRecord {
            q: [i(0), i(1), i(2)],
            class: b[6],
            intensity: b[7],
        })
    }
}

/// Every record of a payload, or an error if its length is not a whole number of records.
pub fn decode_points(payload: &[u8]) -> Result<Vec<PointRecord>, String> {
    if !payload.len().is_multiple_of(POINT_RECORD_BYTES) {
        return Err(format!(
            "point-cloud payload of {} bytes is not a multiple of {POINT_RECORD_BYTES}",
            payload.len()
        ));
    }
    Ok(payload
        .chunks_exact(POINT_RECORD_BYTES)
        .filter_map(PointRecord::decode)
        .collect())
}

/// Problems with a manifest against its payload: format, size, frame ranges
/// in order and inside the payload, class bytes inside `classNames`.
pub fn point_cloud_problems(m: &PointCloudManifest, payload: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    if m.format != POINT_CLOUD_FORMAT {
        out.push(format!("format {:?}, expected {POINT_CLOUD_FORMAT:?}", m.format));
    }
    if m.payload_bytes != payload.len() as u64 {
        out.push(format!("payloadBytes {} but the payload has {}", m.payload_bytes, payload.len()));
    }
    if !(m.unit_m > 0.0) {
        out.push(format!("unitM {} must be positive", m.unit_m));
    }
    let points = match decode_points(payload) {
        Ok(p) => p,
        Err(e) => {
            out.push(e);
            return out;
        }
    };
    let mut next = 0u64;
    for (i, f) in m.frames.iter().enumerate() {
        if f.offset as u64 != next {
            out.push(format!("frame {i}: offset {} but the previous frame ends at {next}", f.offset));
        }
        next = f.offset as u64 + f.count as u64;
        if i > 0 && f.t < m.frames[i - 1].t {
            out.push(format!("frame {i}: t {} before the previous frame", f.t));
        }
    }
    if next != points.len() as u64 {
        out.push(format!("frames cover {next} points, the payload has {}", points.len()));
    }
    if let Some(p) = points.iter().find(|p| p.class as usize >= m.class_names.len()) {
        out.push(format!("class byte {} outside classNames ({})", p.class, m.class_names.len()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_round_trip_through_bytes() {
        let origin = [3.0, 2.0, 0.0];
        let p = [4.2345, 0.5, 1.8764];
        let r = PointRecord::quantise(p, origin, 0.001, 3, 200).unwrap();
        let mut b = Vec::new();
        r.encode(&mut b);
        assert_eq!(b.len(), POINT_RECORD_BYTES);
        let d = PointRecord::decode(&b).unwrap();
        assert_eq!(d, r);
        // Within half a quantisation step of the original point.
        let w = d.world(origin, 0.001);
        for k in 0..3 {
            assert!((w[k] - p[k]).abs() <= 0.0005 + 1e-6, "axis {k}: {} vs {}", w[k], p[k]);
        }
        assert_eq!(PointRecord::quantise([40.0, 0.0, 0.0], [0.0; 3], 0.001, 0, 0), None);
    }

    #[test]
    fn manifest_checks_catch_bad_ranges_and_classes() {
        let mut payload = Vec::new();
        for k in 0..5 {
            PointRecord::quantise([k as f32 * 0.1, 0.0, 0.0], [0.0; 3], 0.001, (k % 2) as u8, 0)
                .unwrap()
                .encode(&mut payload);
        }
        let frame = |t, offset, count| PointCloudFrame {
            t,
            offset,
            count,
            sensor_position: [0.0; 3],
            sensor_axis: [1.0, 0.0, 0.0],
        };
        let mut m = PointCloudManifest {
            format: POINT_CLOUD_FORMAT.into(),
            sensor_id: "robot-depth".into(),
            sensor_part: "Intel RealSense D435".into(),
            source: "test".into(),
            recording: "r".into(),
            recording_sha256: String::new(),
            payload: "r.bin".into(),
            payload_sha256: String::new(),
            payload_bytes: payload.len() as u64,
            unit_m: 0.001,
            origin: [0.0; 3],
            class_names: vec!["other".into(), "floor".into()],
            intensity: "none".into(),
            frames: vec![frame(0.0, 0, 2), frame(0.1, 2, 3)],
        };
        assert!(point_cloud_problems(&m, &payload).is_empty());
        m.frames[1].offset = 3;
        m.class_names.truncate(1);
        let p = point_cloud_problems(&m, &payload);
        assert!(p.iter().any(|s| s.contains("offset 3")), "{p:?}");
        assert!(p.iter().any(|s| s.contains("class byte 1")), "{p:?}");
        assert!(!decode_points(&payload[..7]).unwrap_err().is_empty());
    }
}

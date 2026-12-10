//! Writes the room node's point clouds as `vigil-pointcloud/1` files
//! (vigil_contract::pointcloud): `<name>.json` (manifest) beside
//! `<name>.bin` (8-byte records), with the payload's and the source
//! recording's sha256, then reads them back and checks them with the
//! contract's own validator.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use vigil_contract::pointcloud::{
    point_cloud_problems, PointCloudFrame, PointCloudManifest, PointRecord, POINT_CLOUD_FORMAT,
};
use vigil_perception::cloud::{CloudPoint, INTENSITY};

/// Quantisation step of the ceiling cloud, m (the format's 1 mm).
pub const UNIT_M: f32 = 0.001;

pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The cloud as it accumulates, frame by frame.
pub struct CloudFile {
    pub manifest: PointCloudManifest,
    payload: Vec<u8>,
}

impl CloudFile {
    /// `origin`: world point the coordinates are quantised from (the room's
    /// floor corner); `class_names`: the model's classes.
    pub fn new(
        sensor_id: &str,
        sensor_part: &str,
        source: &str,
        recording: &str,
        recording_sha256: &str,
        origin: [f32; 3],
        class_names: Vec<String>,
    ) -> Self {
        CloudFile {
            manifest: PointCloudManifest {
                format: POINT_CLOUD_FORMAT.into(),
                sensor_id: sensor_id.into(),
                sensor_part: sensor_part.into(),
                source: source.into(),
                recording: recording.into(),
                recording_sha256: recording_sha256.into(),
                payload: String::new(),
                payload_sha256: String::new(),
                payload_bytes: 0,
                unit_m: UNIT_M,
                origin,
                class_names,
                intensity: INTENSITY.into(),
                frames: Vec::new(),
            },
            payload: Vec::new(),
        }
    }

    /// Add one camera frame's points measured from `sensor_position` along `sensor_axis`.
    /// Points outside the format's range are dropped (none inside a room).
    pub fn push(&mut self, t: f32, points: &[CloudPoint], sensor_position: [f32; 3], sensor_axis: [f32; 3]) {
        let offset = (self.payload.len() / vigil_contract::pointcloud::POINT_RECORD_BYTES) as u32;
        let mut count = 0;
        for p in points {
            if let Some(r) = PointRecord::quantise(p.p, self.manifest.origin, UNIT_M, p.class, p.intensity) {
                r.encode(&mut self.payload);
                count += 1;
            }
        }
        self.manifest.frames.push(PointCloudFrame {
            t,
            offset,
            count,
            sensor_position,
            sensor_axis,
        });
    }

    /// Write `<dir>/<name>.json` and `<dir>/<name>.bin`, read them back and
    /// validate; returns the manifest path.
    pub fn write(mut self, dir: &Path, name: &str) -> Result<PathBuf, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let bin = dir.join(format!("{name}.bin"));
        let json = dir.join(format!("{name}.json"));
        self.manifest.payload = format!("{name}.bin");
        self.manifest.payload_sha256 = sha256_hex(&self.payload);
        self.manifest.payload_bytes = self.payload.len() as u64;
        std::fs::write(&bin, &self.payload).map_err(|e| format!("{}: {e}", bin.display()))?;
        let text = serde_json::to_string_pretty(&self.manifest).map_err(|e| e.to_string())? + "\n";
        std::fs::write(&json, text).map_err(|e| format!("{}: {e}", json.display()))?;
        check(&json)?;
        Ok(json)
    }
}

/// Validate a written cloud: the manifest parses, the payload's sha256 and
/// size match, and the contract's checks pass.
pub fn check(manifest_path: &Path) -> Result<PointCloudManifest, String> {
    let text = std::fs::read_to_string(manifest_path).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let m: PointCloudManifest = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let bin = manifest_path.with_file_name(&m.payload);
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    if sha256_hex(&payload) != m.payload_sha256 {
        return Err(format!("{}: payload sha256 does not match the manifest", bin.display()));
    }
    let problems = point_cloud_problems(&m, &payload);
    if !problems.is_empty() {
        return Err(format!("{}: {}", manifest_path.display(), problems.join("; ")));
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_valid_cloud_and_reads_it_back() {
        let dir = std::env::temp_dir().join(format!("vigil-cloud-file-test-{}", std::process::id()));
        let mut f = CloudFile::new(
            "ceiling-camera",
            "Camera Module 3 Wide NoIR (IMX708)",
            "test",
            "rec",
            "00",
            [0.0, 0.0, 0.0],
            vec!["floor".into(), "person".into()],
        );
        let pts = [
            CloudPoint { p: [1.0, 2.0, 0.0], class: 0, intensity: 10 },
            CloudPoint { p: [1.5, 2.5, 1.2], class: 1, intensity: 200 },
        ];
        f.push(0.0, &pts, [4.38, 0.12, 2.36], [-0.6, 0.55, -0.56]);
        f.push(0.2, &pts[1..], [4.38, 0.12, 2.36], [-0.6, 0.55, -0.56]);
        let path = f.write(&dir, "cloud").unwrap();
        let m = check(&path).unwrap();
        assert_eq!(m.frames.len(), 2);
        assert_eq!((m.frames[1].offset, m.frames[1].count), (2, 1));
        assert_eq!(m.payload_bytes, 3 * 8);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

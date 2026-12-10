//! The room node network's outputs, frame by frame, kept on disk so that the
//! perceiver's post-processing (decode, tracking, the walker estimate, the
//! state filter) can be run again on the same frames without the render and
//! the inference (`vigil_reperceive --save-outputs FILE`, `--outputs FILE`).
//! Scoring and development only: a post-processing change measured on the
//! very network outputs a full run gave.
//!
//! The file: `MAGIC`, one JSON header line (`Header`: the model's sha256 and
//! the recording's id), then one record per frame: its time `t` (f32), whether
//! the model has a depth output (u8), the lengths of `seg`, `posture`, `heat`
//! and `depth` (u32 each), then their values (f32), all little-endian. The
//! values are the model's own f32s, bit for bit: the replay is exact.

use std::io::{BufRead, Write};
use vigil_perception::model::Outputs;

/// The file's first bytes.
pub const MAGIC: &[u8; 8] = b"VGNOUT01";

/// What the outputs were made with.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Header {
    pub model_sha256: String,
    pub recording: String,
}

/// Writes `MAGIC` and the header, then one record per `frame` call.
pub struct Writer<W: Write> {
    w: W,
    buf: Vec<u8>,
}

impl<W: Write> Writer<W> {
    pub fn new(mut w: W, header: &Header) -> std::io::Result<Self> {
        w.write_all(MAGIC)?;
        let mut line = serde_json::to_vec(header).map_err(std::io::Error::other)?;
        line.push(b'\n');
        w.write_all(&line)?;
        Ok(Writer { w, buf: Vec::new() })
    }

    pub fn frame(&mut self, t: f32, o: &Outputs) -> std::io::Result<()> {
        let depth: &[f32] = o.depth.as_deref().unwrap_or(&[]);
        let parts: [&[f32]; 4] = [&o.seg, &o.posture, &o.heat, depth];
        self.buf.clear();
        self.buf.extend_from_slice(&t.to_le_bytes());
        self.buf.push(u8::from(o.depth.is_some()));
        for p in parts {
            self.buf.extend_from_slice(&(p.len() as u32).to_le_bytes());
        }
        for p in parts {
            for v in p {
                self.buf.extend_from_slice(&v.to_le_bytes());
            }
        }
        self.w.write_all(&self.buf)
    }

    pub fn finish(mut self) -> std::io::Result<W> {
        self.w.flush()?;
        Ok(self.w)
    }
}

/// Reads a file `Writer` wrote, one record at a time.
pub struct Reader<R: BufRead> {
    r: R,
    pub header: Header,
}

impl<R: BufRead> Reader<R> {
    pub fn new(mut r: R) -> Result<Self, String> {
        let mut magic = [0u8; 8];
        r.read_exact(&mut magic).map_err(|e| format!("no outputs file: {e}"))?;
        if &magic != MAGIC {
            return Err("not a network outputs file (no VGNOUT01)".into());
        }
        let mut line = Vec::new();
        r.read_until(b'\n', &mut line).map_err(|e| e.to_string())?;
        let header = serde_json::from_slice(&line).map_err(|e| format!("outputs header: {e}"))?;
        Ok(Reader { r, header })
    }

    /// The next record, None at the end of the file.
    pub fn next_frame(&mut self) -> Result<Option<(f32, Outputs)>, String> {
        let mut head = [0u8; 4 + 1 + 16];
        match self.r.read_exact(&mut head[..4]) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(e) => return Err(e.to_string()),
        }
        self.r.read_exact(&mut head[4..]).map_err(|e| format!("a truncated record: {e}"))?;
        let t = f32::from_le_bytes(head[0..4].try_into().unwrap());
        let has_depth = head[4] != 0;
        let len = |k: usize| u32::from_le_bytes(head[5 + 4 * k..9 + 4 * k].try_into().unwrap()) as usize;
        let mut read = |n: usize| -> Result<Vec<f32>, String> {
            let mut b = vec![0u8; 4 * n];
            self.r.read_exact(&mut b).map_err(|e| format!("a truncated record at t {t}: {e}"))?;
            Ok(b.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect())
        };
        let (seg, posture, heat, depth) = (read(len(0))?, read(len(1))?, read(len(2))?, read(len(3))?);
        Ok(Some((t, Outputs { seg, posture, heat, depth: has_depth.then_some(depth) })))
    }

    /// The record at time `t`, skipping the ones before it (records are in
    /// time order). Err when the file has none at `t`.
    pub fn frame_at(&mut self, t: f32) -> Result<Outputs, String> {
        loop {
            match self.next_frame()? {
                Some((u, o)) if u.to_bits() == t.to_bits() => return Ok(o),
                Some((u, _)) if u < t => continue,
                Some((u, _)) => return Err(format!("the outputs file has no frame at t {t} (next at {u})")),
                None => return Err(format!("the outputs file ends before t {t}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outputs(k: f32, depth: bool) -> Outputs {
        Outputs {
            seg: vec![k, -1.5, f32::MIN_POSITIVE],
            posture: vec![k * 2.0],
            heat: vec![0.25; 5],
            depth: depth.then(|| vec![k.ln_1p(), f32::MAX]),
        }
    }

    fn same(a: &Outputs, b: &Outputs) -> bool {
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        bits(&a.seg) == bits(&b.seg) && bits(&a.posture) == bits(&b.posture) && bits(&a.heat) == bits(&b.heat) && a.depth.as_deref().map(bits) == b.depth.as_deref().map(bits)
    }

    /// Records come back bit for bit, with and without depth, in order; the
    /// header with them; the end of the file is None.
    #[test]
    fn outputs_are_kept_bit_for_bit() {
        let header = Header { model_sha256: "ab".repeat(32), recording: "wing_night_apt-4".into() };
        let mut w = Writer::new(Vec::new(), &header).unwrap();
        let frames = [(0.2f32, outputs(1.0, true)), (0.4, outputs(2.0, false)), (0.6, outputs(3.0, true))];
        for (t, o) in &frames {
            w.frame(*t, o).unwrap();
        }
        let bytes = w.finish().unwrap();
        let mut r = Reader::new(std::io::Cursor::new(&bytes)).unwrap();
        assert_eq!(r.header, header);
        for (t, o) in &frames {
            let (u, got) = r.next_frame().unwrap().expect("a record");
            assert_eq!(u.to_bits(), t.to_bits());
            assert!(same(&got, o), "{got:?} against {o:?}");
        }
        assert!(r.next_frame().unwrap().is_none());
    }

    /// `frame_at` skips earlier records and refuses a time the file lacks.
    #[test]
    fn a_frame_is_found_by_its_time() {
        let header = Header { model_sha256: String::new(), recording: String::new() };
        let mut w = Writer::new(Vec::new(), &header).unwrap();
        for (t, k) in [(0.2f32, 1.0), (0.4, 2.0), (0.6, 3.0)] {
            w.frame(t, &outputs(k, true)).unwrap();
        }
        let bytes = w.finish().unwrap();
        let mut r = Reader::new(std::io::Cursor::new(&bytes)).unwrap();
        assert!(same(&r.frame_at(0.4).unwrap(), &outputs(2.0, true)));
        assert!(r.frame_at(0.5).unwrap_err().contains("no frame at t 0.5"));
        let mut r = Reader::new(std::io::Cursor::new(&bytes)).unwrap();
        assert!(r.frame_at(0.8).unwrap_err().contains("ends before t 0.8"));
        assert!(Reader::new(std::io::Cursor::new(b"VGNOUT00{}\n".to_vec())).is_err());
    }
}

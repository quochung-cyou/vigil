//! Minimal reader for MATLAB Level 5 MAT-files (the format the public
//! clinical radar dataset ships in): top-level double arrays, plain or in
//! miCOMPRESSED (zlib) elements. Layout per "MAT-File Format" (MathWorks,
//! Level 5 MAT-file format: 128-byte header, then tagged data elements;
//! miMATRIX = 14, miCOMPRESSED = 15, miDOUBLE = 9, miINT32 = 5, miINT8 = 1,
//! class mxDOUBLE_CLASS = 6; small data elements pack the tag in 4 bytes).
//! Anything else is skipped by name.

use flate2::read::ZlibDecoder;
use std::collections::BTreeMap;
use std::io::Read;

const MI_INT8: u32 = 1;
const MI_INT32: u32 = 5;
const MI_UINT32: u32 = 6;
const MI_DOUBLE: u32 = 9;
const MI_MATRIX: u32 = 14;
const MI_COMPRESSED: u32 = 15;
const MX_DOUBLE_CLASS: u8 = 6;

#[derive(Debug)]
pub enum MatError {
    Format(String),
    Io(std::io::Error),
}

impl std::fmt::Display for MatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MatError::Format(s) => write!(f, "MAT format: {s}"),
            MatError::Io(e) => write!(f, "MAT io: {e}"),
        }
    }
}

impl std::error::Error for MatError {}

fn u32_at(b: &[u8], o: usize) -> Result<u32, MatError> {
    b.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| MatError::Format(format!("truncated at {o}")))
}

/// Read one tag at `o`: (type, size, payload offset, offset of the next element).
fn tag(b: &[u8], o: usize) -> Result<(u32, usize, usize, usize), MatError> {
    let w = u32_at(b, o)?;
    if w >> 16 != 0 {
        // Small data element: size in the upper 16 bits, data in the next 4 bytes.
        let (t, n) = (w & 0xffff, (w >> 16) as usize);
        Ok((t, n, o + 4, o + 8))
    } else {
        let n = u32_at(b, o + 4)? as usize;
        let next = o + 8 + n + ((8 - n % 8) % 8);
        Ok((w, n, o + 8, next))
    }
}

/// Parse an miMATRIX payload; returns (name, values) for real double arrays.
fn matrix(b: &[u8]) -> Result<Option<(String, Vec<f64>)>, MatError> {
    let (t, n, p, mut o) = tag(b, 0)?;
    if t != MI_UINT32 || n < 8 {
        return Err(MatError::Format("array flags".into()));
    }
    let class = b[p];
    let complex = b[p + 1] & 0x08 != 0;
    let (t, _n, _p, next) = tag(b, o)?;
    if t != MI_INT32 {
        return Err(MatError::Format("dimensions".into()));
    }
    o = next;
    let (t, n, p, next) = tag(b, o)?;
    if t != MI_INT8 {
        return Err(MatError::Format("array name".into()));
    }
    let name = String::from_utf8_lossy(&b[p..p + n]).into_owned();
    o = next;
    if class != MX_DOUBLE_CLASS || complex {
        return Ok(None);
    }
    let (t, n, p, _next) = tag(b, o)?;
    let vals = match t {
        MI_DOUBLE => b[p..p + n].chunks_exact(8).map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect(),
        // MATLAB may store doubles in a smaller integer type when exact.
        MI_INT8 => b[p..p + n].iter().map(|&x| x as i8 as f64).collect(),
        2 => b[p..p + n].to_vec().into_iter().map(|x| x as f64).collect(),
        3 => b[p..p + n].chunks_exact(2).map(|c| i16::from_le_bytes(c.try_into().unwrap()) as f64).collect(),
        4 => b[p..p + n].chunks_exact(2).map(|c| u16::from_le_bytes(c.try_into().unwrap()) as f64).collect(),
        MI_INT32 => b[p..p + n].chunks_exact(4).map(|c| i32::from_le_bytes(c.try_into().unwrap()) as f64).collect(),
        MI_UINT32 => b[p..p + n].chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap()) as f64).collect(),
        7 => b[p..p + n].chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap()) as f64).collect(),
        other => return Err(MatError::Format(format!("{name}: data type {other}"))),
    };
    Ok(Some((name, vals)))
}

/// The real double arrays of a MAT v5 file, by name (flattened column-major),
/// and what was unusual about reading them.
#[derive(Debug, Default)]
pub struct MatFile {
    pub doubles: BTreeMap<String, Vec<f64>>,
    /// One line per compressed element whose zlib stream ends without its
    /// final block and checksum while holding the whole declared element (two
    /// recordings of the public radar dataset; SciPy's reader reads them the
    /// same way, as it only takes the bytes the element declares).
    pub notes: Vec<String>,
}

/// All real double arrays of a MAT v5 file, by name (flattened column-major).
pub fn read_doubles(bytes: &[u8]) -> Result<BTreeMap<String, Vec<f64>>, MatError> {
    read(bytes).map(|f| f.doubles)
}

/// [`read_doubles`] with the reading notes ([`MatFile::notes`]). A compressed
/// element whose stream stops before the element it declares is complete is
/// an error, never skipped.
pub fn read(bytes: &[u8]) -> Result<MatFile, MatError> {
    if bytes.len() < 128 || !bytes.starts_with(b"MATLAB 5.0 MAT-file") {
        return Err(MatError::Format("not a Level 5 MAT-file".into()));
    }
    if &bytes[126..128] != b"IM" {
        return Err(MatError::Format("big-endian MAT-files are not supported".into()));
    }
    let mut out = MatFile::default();
    let mut o = 128;
    while o + 8 <= bytes.len() {
        let (t, n, p, next) = tag(bytes, o)?;
        let el = &bytes[p..(p + n).min(bytes.len())];
        let payload: Vec<u8>;
        let mut unterminated: Option<String> = None;
        let m = match t {
            MI_COMPRESSED => {
                let mut d = Vec::new();
                // On an error, read_to_end keeps the bytes decoded so far in `d`.
                let res = ZlibDecoder::new(el).read_to_end(&mut d);
                if d.len() < 8 {
                    return Err(MatError::Format(format!("compressed element at byte {o}: {} bytes decoded{}", d.len(), res.err().map(|e| format!(" ({e})")).unwrap_or_default())));
                }
                let (_, inn, ip, _) = tag(&d, 0)?;
                if let Err(e) = res {
                    if d.len() < ip + inn {
                        return Err(MatError::Format(format!("compressed element at byte {o}: {e}; {} of its {} bytes decoded", d.len(), ip + inn)));
                    }
                    unterminated = Some(format!("compressed element at byte {o}: {e}, but all {} bytes it declares were decoded (no checksum to verify)", ip + inn));
                }
                payload = d;
                let (it, inn, ip, _) = tag(&payload, 0)?;
                if it != MI_MATRIX {
                    if let Some(note) = unterminated.take() {
                        out.notes.push(format!("an element of type {it}: {note}"));
                    }
                    o = if t == MI_COMPRESSED { p + n } else { next };
                    continue;
                }
                matrix(&payload[ip..ip + inn])?
            }
            MI_MATRIX => matrix(el)?,
            _ => None,
        };
        if let Some(note) = unterminated {
            let name = m.as_ref().map(|(n, _)| n.as_str()).unwrap_or("an element not read");
            out.notes.push(format!("{name}: {note}"));
        }
        if let Some((name, v)) = m {
            out.doubles.insert(name, v);
        }
        // Compressed elements are not padded to 8 bytes.
        o = if t == MI_COMPRESSED { p + n } else { next };
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a plain (uncompressed) MAT v5 file with one double column vector.
    fn file_with(name: &str, vals: &[f64]) -> Vec<u8> {
        let mut h = b"MATLAB 5.0 MAT-file, test".to_vec();
        h.resize(116, b' ');
        h.extend_from_slice(&[0u8; 8]);
        h.extend_from_slice(&0x0100u16.to_le_bytes());
        h.extend_from_slice(b"IM");
        let mut m = Vec::new();
        let push = |m: &mut Vec<u8>, t: u32, data: &[u8]| {
            m.extend_from_slice(&t.to_le_bytes());
            m.extend_from_slice(&(data.len() as u32).to_le_bytes());
            m.extend_from_slice(data);
            while m.len() % 8 != 0 {
                m.push(0);
            }
        };
        push(&mut m, MI_UINT32, &[MX_DOUBLE_CLASS, 0, 0, 0, 0, 0, 0, 0]);
        let dims: Vec<u8> = [vals.len() as i32, 1].iter().flat_map(|d| d.to_le_bytes()).collect();
        push(&mut m, MI_INT32, &dims);
        push(&mut m, MI_INT8, name.as_bytes());
        let data: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
        push(&mut m, MI_DOUBLE, &data);
        h.extend_from_slice(&MI_MATRIX.to_le_bytes());
        h.extend_from_slice(&(m.len() as u32).to_le_bytes());
        h.extend_from_slice(&m);
        h
    }

    #[test]
    fn reads_a_double_vector_back() {
        let v = [1.5, -2.25, 3.0e6];
        let f = file_with("radar_i", &v);
        let r = read_doubles(&f).unwrap();
        assert_eq!(r["radar_i"], v.to_vec());
    }

    /// The same file with its matrix in an miCOMPRESSED element, the zlib
    /// stream finished (`terminated`) or stopped after a sync flush, with
    /// all of the element's bytes decodable but no final block or checksum,
    /// optionally cut further by `cut` bytes.
    fn compressed_file_with(name: &str, vals: &[f64], terminated: bool, cut: usize) -> Vec<u8> {
        use flate2::write::ZlibEncoder;
        use std::io::Write;
        let plain = file_with(name, vals);
        let (header, element) = plain.split_at(128);
        let mut z = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(element).unwrap();
        let mut stream = if terminated {
            z.finish().unwrap()
        } else {
            z.flush().unwrap();
            z.get_ref().clone()
        };
        stream.truncate(stream.len() - cut);
        let mut f = header.to_vec();
        f.extend_from_slice(&MI_COMPRESSED.to_le_bytes());
        f.extend_from_slice(&(stream.len() as u32).to_le_bytes());
        f.extend_from_slice(&stream);
        f
    }

    #[test]
    fn an_unterminated_stream_holding_the_whole_element_is_read_and_noted() {
        let v: Vec<f64> = (0..500).map(|k| (k as f64 * 0.37).sin()).collect();
        let ok = read(&compressed_file_with("tfm_icg", &v, true, 0)).unwrap();
        assert_eq!(ok.doubles["tfm_icg"], v);
        assert!(ok.notes.is_empty());
        let open = read(&compressed_file_with("tfm_icg", &v, false, 0)).unwrap();
        assert_eq!(open.doubles["tfm_icg"], v);
        assert_eq!(open.notes.len(), 1);
        assert!(open.notes[0].starts_with("tfm_icg: compressed element at byte 128:"), "{:?}", open.notes);
    }

    #[test]
    fn a_stream_cut_inside_the_element_is_an_error_not_a_skip() {
        let v: Vec<f64> = (0..500).map(|k| (k as f64 * 0.37).sin()).collect();
        let e = read(&compressed_file_with("radar_i", &v, false, 200)).unwrap_err();
        assert!(e.to_string().contains("bytes decoded"), "{e}");
    }
}

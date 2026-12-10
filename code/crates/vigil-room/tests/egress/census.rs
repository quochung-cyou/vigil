//! The egress census's machinery, shared by tests/egress.rs (the census itself)
//! and tests/site_outbox.rs (the same checks on the outbox's real stream):
//!
//! - [`Probe`], a `serde::Serializer` that records every field an outbound
//!   value writes as `(owner type, variant, field) → kind`, the kind telling
//!   u8 from other integers, floats, strings and bytes, with the longest
//!   sequence and every string seen in that field. It records by owner type,
//!   so a recursive type (`HostRep::Batch`, `HostRep::Once`) adds no rows. It
//!   parses the site-map documents ([`DOCS`]) and records them too.
//! - [`Census`], the committed list (tests/egress_census.txt) of every such
//!   field with its class, and [`problems`], every way a record breaks it.
//!
//! A class names what a field may carry. Tokens, comma-separated:
//! - `num`, `bool`, `enum`, `struct` (classed under its own type), `unit`: a
//!   field with no string and no sequence;
//! - one for the field's strings: `id≤128` (1 to 128 bytes of printable ASCII,
//!   the contract's `valid_command_id` rule), `hex64` (a sha256), `hex16` (a
//!   u64 nonce), `sig86` (an Ed25519 signature in base64url), `text≤T` (free
//!   text, [`bound`] "T"), `doc:sitemap` (a site map, [`DOCS`]),
//!   `blob:surfaces` / `blob:occupancy` (the site map's two encoded fields,
//!   which must decode exactly);
//! - `seq≤NAME` for each level of sequence, outermost first ([`bound`]).
//!
//! Always refused, whatever the class: bytes, a u8 inside a sequence or a
//! tuple (`Vec<u8>`, `[u8; N]`), and a fixed array longer than [`MAX_TUPLE`].
//! A field whose type, variant or name looks like an image ([`IMAGE_WORDS`])
//! also needs `reviewed` after its class.

#![allow(dead_code)]

use serde::ser::{self, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;
use vigil_contract::{OccupancyGrid, SiteMap};

/// The committed census.
pub fn census_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/egress_census.txt")
}

/// `VIGIL_BLESS_EGRESS=1`: the census test rewrites the file from what the fixtures record.
pub const BLESS_ENV: &str = "VIGIL_BLESS_EGRESS";

/// Internally tagged enums: (type, tag field). Serde writes them as a struct of
/// that name whose first field is the tag; the tag's value is the variant.
pub const TAGS: &[(&str, &str)] = &[("UplinkBody", "type")];

/// The string fields that hold a site map's JSON: parsed with
/// `SiteMap::parse_strict`, their encoded fields decoded, and recorded.
pub const DOCS: &[(&str, &str, &str)] = &[("SiteReq", "Map", "document"), ("MapUpload", "-", "document")];

/// The site map's encoded fields and their classes.
pub const BLOBS: &[(&str, &str, &str, &str)] =
    &[("MapSurfaces", "-", "points", "blob:surfaces"), ("OccupancyGrid", "-", "cells", "blob:occupancy")];

/// Words that make a field look like an image (case-insensitive, anywhere in its
/// type, variant or name): such a field needs `reviewed` in the census.
pub const IMAGE_WORDS: &[&str] = &["image", "frame", "pixel", "jpeg", "png", "thumb", "photo", "video", "rgb", "bitmap"];

/// `id≤128` is the contract's command-id rule (`valid_command_id`), the longest id it allows.
const _: () = assert!(vigil_contract::MAX_COMMAND_ID_BYTES == 128);

/// The bounds the classes name, each with where it comes from: a product
/// constant where one exists, otherwise [D]. A [D] bound is set above the
/// longest value of the corpus: the committed recordings of the product's
/// outputs (tests/egress.rs `corpus`, which prints what it measures: run
/// `cargo test -p vigil-room --test egress the_committed -- --nocapture`),
/// with the room node's outbox stream (tests/site_outbox.rs: breathing only,
/// no text or sequence beyond the batch). Measured 2026-11-15 at 7deb9a4.
/// The corpus is short (an 18-minute home night, the HIL's 420 s, the QNX
/// closed loop), so a count that grows with a night or a site gets about 4×
/// or more; one fixed by configuration gets less.
pub fn bound(name: &str) -> Option<usize> {
    Some(match name {
        // Free text, bytes: the contract's event-message bound, which the room node applies
        // where it makes an event (vigil_contract::event_message). Longest measured: 207, a
        // provenance note of a room node's night summary (wing_night_log); the longest event
        // message is 191 (a robot mission event, wing_night_apt-1). 256 is 24 % over 207.
        "T" => vigil_contract::MAX_EVENT_MESSAGE_BYTES,
        // Messages per uplink batch: the gateway's own limit (vigil-uplink Policy, 500).
        // Measured: the corpus's 237 messages, sent in batches of that limit, make one.
        "BATCH" => vigil_uplink::Policy::default().max_batch_messages,
        // The perception model's keypoints (14) and segmentation classes (8 in v2)
        // (vigil-perception spec.rs). Measured: 14 and 8.
        "KEYPOINTS" => vigil_perception::spec::KEYPOINTS.len(),
        "CLASSES" => vigil_perception::spec::SEG_CLASSES.len().max(vigil_perception::spec::SEG_CLASSES_V2.len()),
        // 30 s epochs in a day, 2880: no night window is longer (vigil-insights clock.rs).
        // A timeline segment is at least one epoch. Longest measured: 36 epochs.
        "EPOCHS" => (vigil_insights::clock::DAY_S / vigil_insights::clock::EPOCH_S) as usize,
        // A door connects one room (an exterior door) or two (sitemap.rs MappedDoor).
        "CONNECTS" => 2,
        // The nodes the gateway's IpcBench measures: ceiling, care and robot (gateway.rs).
        "IPC_NODES" => 3,
        // [D] Round trips per node in one IpcBench: vigil-hil bench's default --count, 2000.
        // Not in the corpus.
        "IPC_ROUNDS" => 2000,
        // [D] Requests in one HostReq::Batch: vigil-hil's radar batch (radar.rs RADAR_BATCH,
        // 100), the only host that batches. Not in the corpus.
        "HOST_BATCH" => 100,
        // [D] People in one perception frame. Longest measured: 4.
        "PEOPLE" => 16,
        // [D] Bins of one breathing-band spectrum, fixed by the radar's configuration.
        // Longest measured: 186.
        "PSD" => 256,
        // [D] Points of the robot's planned path. Longest measured: 7.
        "PATH" => 64,
        // [D] Mission events in one robot tick. Longest measured: 3.
        "MISSION_EVENTS" => 16,
        // [D] Alerts in one care reply. Longest measured: 3.
        "ALERTS" => 16,
        // [D] Episodes in one care reply (all of a boot's, for CareReq::Episodes). Longest
        // measured: 1 per apartment night; a boot can last many nights.
        "EPISODES" => 64,
        // [D] Raises, headlines, responses, refusals or applied commands of one episode.
        // Longest measured: 9 (robot responses).
        "EPISODE_ITEMS" => 64,
        // [D] Unanswered staff commands for one room node (SiteRep::Commands). Longest
        // measured: 4, all the commands one room node answered in a night.
        "COMMANDS" => 16,
        // [D] Inputs or notes of one provenance. Longest measured: 1.
        "PROVENANCE" => 16,
        // [D] Design values of one night summary, fixed by the code. Longest measured: 11.
        "PARAMETERS" => 32,
        // [D] Rooms, walls, doors, furniture, zones or sensors of one site map, and the
        // points of a polygon. Not measured: no site map is committed. A robot maps one
        // apartment, and vigil-mapping writes a room as a 4-point rectangle (sitemap.rs).
        "MAP_ITEMS" => 256,
        "POLYGON" => 64,
        _ => return None,
    })
}

// ---- kinds ------------------------------------------------------------------

/// What serde wrote for a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// No value seen: a None or an empty sequence.
    Unseen,
    U8,
    /// Any other integer, by its Rust name.
    Int(&'static str),
    Float(&'static str),
    Bool,
    Char,
    Str,
    Bytes,
    Unit,
    /// An internally tagged enum's tag ([`TAGS`]).
    Tag,
    Opt(Box<Kind>),
    Seq(Box<Kind>),
    Tuple(Vec<Kind>),
    Map(Box<Kind>, Box<Kind>),
    Struct(String),
    Enum(String),
    /// Two values of one field were written differently.
    Mixed(String),
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let list = |ks: &[Kind]| ks.iter().map(|k| k.to_string()).collect::<Vec<_>>().join(",");
        match self {
            Kind::Unseen => write!(f, "?"),
            Kind::U8 => write!(f, "u8"),
            Kind::Int(n) | Kind::Float(n) => write!(f, "{n}"),
            Kind::Bool => write!(f, "bool"),
            Kind::Char => write!(f, "char"),
            Kind::Str => write!(f, "str"),
            Kind::Bytes => write!(f, "bytes"),
            Kind::Unit => write!(f, "unit"),
            Kind::Tag => write!(f, "tag"),
            Kind::Opt(k) => write!(f, "opt<{k}>"),
            Kind::Seq(k) => write!(f, "seq<{k}>"),
            Kind::Tuple(ks) => write!(f, "tuple<{}>", list(ks)),
            Kind::Map(k, v) => write!(f, "map<{k},{v}>"),
            Kind::Struct(n) => write!(f, "struct:{n}"),
            Kind::Enum(n) => write!(f, "enum:{n}"),
            Kind::Mixed(s) => write!(f, "mixed({s})"),
        }
    }
}

const INTS: [&str; 9] = ["u16", "u32", "u64", "u128", "i8", "i16", "i32", "i64", "i128"];

impl Kind {
    /// Read a kind as `Display` writes it.
    pub fn parse(s: &str) -> Result<Kind, String> {
        match Kind::parse_at(s) {
            Ok((k, "")) => Ok(k),
            Ok((_, rest)) => Err(format!("kind {s:?}: {rest:?} left over")),
            Err(e) => Err(format!("kind {s:?}: {e}")),
        }
    }

    fn parse_at(s: &str) -> Result<(Kind, &str), String> {
        let end = s.find(|c: char| matches!(c, '<' | '>' | ',')).unwrap_or(s.len());
        let (word, rest) = s.split_at(end);
        let leaf = match word {
            "?" => Some(Kind::Unseen),
            "u8" => Some(Kind::U8),
            "f32" => Some(Kind::Float("f32")),
            "f64" => Some(Kind::Float("f64")),
            "bool" => Some(Kind::Bool),
            "char" => Some(Kind::Char),
            "str" => Some(Kind::Str),
            "bytes" => Some(Kind::Bytes),
            "unit" => Some(Kind::Unit),
            "tag" => Some(Kind::Tag),
            w => INTS.iter().find(|i| **i == w).map(|i| Kind::Int(*i)).or_else(|| {
                w.strip_prefix("struct:").map(|n| Kind::Struct(n.into())).or_else(|| w.strip_prefix("enum:").map(|n| Kind::Enum(n.into())))
            }),
        };
        if let Some(k) = leaf {
            return Ok((k, rest));
        }
        let (mut args, rest) = Kind::parse_args(rest)?;
        let k = match (word, args.len()) {
            ("opt", 1) => Kind::Opt(Box::new(args.remove(0))),
            ("seq", 1) => Kind::Seq(Box::new(args.remove(0))),
            ("tuple", _) => Kind::Tuple(args),
            ("map", 2) => {
                let v = args.remove(1);
                Kind::Map(Box::new(args.remove(0)), Box::new(v))
            }
            _ => return Err(format!("unknown kind {word:?} with {} argument(s)", args.len())),
        };
        Ok((k, rest))
    }

    /// `<kind,kind,…>` at the start of `s`.
    fn parse_args(s: &str) -> Result<(Vec<Kind>, &str), String> {
        let mut rest = s.strip_prefix('<').ok_or_else(|| format!("expected < at {s:?}"))?;
        let mut out = Vec::new();
        loop {
            let (k, r) = Kind::parse_at(rest)?;
            out.push(k);
            match r.as_bytes().first() {
                Some(b',') => rest = &r[1..],
                Some(b'>') => return Ok((out, &r[1..])),
                _ => return Err(format!("expected , or > at {r:?}")),
            }
        }
    }

    /// One kind for two values of the same field.
    pub fn merge(self, other: Kind) -> Kind {
        match (self, other) {
            (Kind::Unseen, k) | (k, Kind::Unseen) => k,
            (Kind::Opt(a), Kind::Opt(b)) => Kind::Opt(Box::new(a.merge(*b))),
            (Kind::Seq(a), Kind::Seq(b)) => Kind::Seq(Box::new(a.merge(*b))),
            (Kind::Map(a, b), Kind::Map(c, d)) => Kind::Map(Box::new(a.merge(*c)), Box::new(b.merge(*d))),
            (Kind::Tuple(a), Kind::Tuple(b)) if a.len() == b.len() => Kind::Tuple(a.into_iter().zip(b).map(|(x, y)| x.merge(y)).collect()),
            (a, b) if a == b => a,
            (a, b) => Kind::Mixed(format!("{a} | {b}")),
        }
    }

    /// A kind recorded from some values is the census's kind, but for what was not seen.
    pub fn fits(&self, census: &Kind) -> bool {
        match (self, census) {
            (Kind::Unseen, _) => true,
            (Kind::Opt(a), Kind::Opt(b)) | (Kind::Seq(a), Kind::Seq(b)) => a.fits(b),
            (Kind::Map(a, b), Kind::Map(c, d)) => a.fits(c) && b.fits(d),
            (Kind::Tuple(a), Kind::Tuple(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.fits(y)),
            (a, b) => a == b,
        }
    }

    /// Every leaf, with whether it is inside a sequence or a tuple.
    fn leaves<'k>(&'k self, inside: bool, out: &mut Vec<(&'k Kind, bool)>) {
        match self {
            Kind::Opt(k) => k.leaves(inside, out),
            Kind::Seq(k) => k.leaves(true, out),
            Kind::Map(k, v) => {
                k.leaves(true, out);
                v.leaves(true, out);
            }
            Kind::Tuple(ks) => ks.iter().for_each(|k| k.leaves(true, out)),
            leaf => out.push((leaf, inside)),
        }
    }

    /// Its longest fixed array (a tuple).
    fn widest_tuple(&self) -> usize {
        match self {
            Kind::Opt(k) | Kind::Seq(k) => k.widest_tuple(),
            Kind::Map(k, v) => k.widest_tuple().max(v.widest_tuple()),
            Kind::Tuple(ks) => ks.iter().map(Kind::widest_tuple).max().unwrap_or(0).max(ks.len()),
            _ => 0,
        }
    }

    /// The class a field's kind leaves no choice about: one with neither
    /// strings nor sequences, whose leaves are all of one sort. Else `?`.
    fn obvious_class(&self) -> String {
        let mut leaves = Vec::new();
        self.leaves(false, &mut leaves);
        let sort = |k: &Kind| match k {
            Kind::U8 | Kind::Int(_) | Kind::Float(_) => "num",
            Kind::Bool => "bool",
            Kind::Enum(_) | Kind::Tag => "enum",
            Kind::Struct(_) => "struct",
            Kind::Unit => "unit",
            _ => "?",
        };
        let sorts: BTreeSet<&str> = leaves.iter().map(|(k, _)| sort(k)).collect();
        match sorts.into_iter().collect::<Vec<_>>()[..] {
            [s] if self.seq_depth() == 0 => s.into(),
            _ => "?".into(),
        }
    }

    /// How deep sequences nest in it.
    fn seq_depth(&self) -> usize {
        match self {
            Kind::Opt(k) => k.seq_depth(),
            Kind::Seq(k) => 1 + k.seq_depth(),
            Kind::Map(k, v) => 1 + k.seq_depth().max(v.seq_depth()),
            Kind::Tuple(ks) => ks.iter().map(Kind::seq_depth).max().unwrap_or(0),
            _ => 0,
        }
    }
}

// ---- the record ---------------------------------------------------------------

/// A field: its owner type, the variant ("-" for a struct) and its name (a
/// Result's arm is `<field>.Ok` / `<field>.Err`, a tuple field its index).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub owner: String,
    pub variant: String,
    pub field: String,
}

impl Key {
    pub fn new(owner: &str, variant: &str, field: &str) -> Key {
        Key { owner: owner.into(), variant: variant.into(), field: field.into() }
    }

    /// `Owner.field`, or `Owner::Variant.field`.
    pub fn parse(s: &str) -> Result<Key, String> {
        let (head, field) = s.split_once('.').ok_or_else(|| format!("{s:?}: no field"))?;
        Ok(match head.split_once("::") {
            Some((owner, variant)) => Key::new(owner, variant, field),
            None => Key::new(head, "-", field),
        })
    }

    fn is(&self, (owner, variant, field): (&str, &str, &str)) -> bool {
        self.owner == owner && self.variant == variant && self.field == field
    }

    fn looks_like_an_image(&self) -> bool {
        let words = format!("{} {} {}", self.owner, self.variant, self.field).to_lowercase();
        IMAGE_WORDS.iter().any(|w| words.contains(w))
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.variant.as_str() {
            "-" => write!(f, "{}.{}", self.owner, self.field),
            v => write!(f, "{}::{v}.{}", self.owner, self.field),
        }
    }
}

/// What one field was seen to carry.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub kind: Option<Kind>,
    /// The longest sequence at each nesting depth, outermost first.
    pub lens: Vec<usize>,
    pub strs: BTreeSet<String>,
}

/// Everything a set of outbound values wrote.
#[derive(Clone, Debug, Default)]
pub struct Record {
    pub rows: BTreeMap<Key, Seen>,
    /// Site-map documents that did not parse strictly or decode exactly.
    pub errors: Vec<String>,
}

impl Record {
    /// Record one outbound value.
    pub fn add<T: Serialize + ?Sized>(&mut self, value: &T) {
        let top = Key::new("-", "-", "-");
        if let Err(e) = value.serialize(Probe { rec: &mut *self, at: top, depth: 0 }) {
            self.errors.push(format!("does not serialise: {e}"));
        }
    }

    fn note(&mut self, key: &Key, kind: Kind) {
        let seen = self.rows.entry(key.clone()).or_default();
        seen.kind = Some(match seen.kind.take() {
            Some(k) => k.merge(kind),
            None => kind,
        });
    }

    fn note_len(&mut self, key: &Key, depth: usize, n: usize) {
        let lens = &mut self.rows.entry(key.clone()).or_default().lens;
        if lens.len() <= depth {
            lens.resize(depth + 1, 0);
        }
        lens[depth] = lens[depth].max(n);
    }

    fn field<T: Serialize + ?Sized>(&mut self, key: Key, value: &T) -> Result<(), Error> {
        let kind = value.serialize(Probe { rec: &mut *self, at: key.clone(), depth: 0 })?;
        self.note(&key, kind);
        Ok(())
    }

    /// A site-map document: strict, its encoded fields exact, then recorded as a value.
    fn document(&mut self, at: &Key, doc: &str) {
        match SiteMap::parse_strict(doc) {
            Err(e) => self.errors.push(format!("{at}: {e}")),
            Ok(map) => {
                if let Err(e) = blobs_decode(&map) {
                    self.errors.push(format!("{at}: {e}"));
                }
                self.add(&map);
            }
        }
    }
}

/// A site map's two encoded fields hold exactly what their counts say, in the
/// product's own encoding: `count` surface points (each 4 bytes of standard,
/// padded base64, which the decoder checks), and w·h occupancy cells written as
/// `OccupancyGrid::encode` writes them (longest runs, plain counts), so no byte
/// of either is spare.
pub fn blobs_decode(map: &SiteMap) -> Result<(), String> {
    let s = &map.surfaces;
    let points = s.decode()?;
    if points.len() != s.count as usize {
        return Err(format!("surfaces: {} points for a count of {}", points.len(), s.count));
    }
    let o = &map.occupancy;
    let cells = o.decode().map_err(|e| format!("occupancy: {e}"))?;
    let canonical = OccupancyGrid::encode(o.origin, o.res, o.w, o.h, cells);
    if canonical.cells != o.cells {
        return Err(format!("occupancy: {} bytes of runs where the encoder writes {}", o.cells.len(), canonical.cells.len()));
    }
    Ok(())
}

// ---- the recording serializer ------------------------------------------------------

#[derive(Debug)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl ser::Error for Error {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Error(msg.to_string())
    }
}

/// Writes nothing: records the value's kind at `at` (`depth` sequences deep in it).
pub struct Probe<'a> {
    rec: &'a mut Record,
    at: Key,
    depth: usize,
}

/// A struct, a variant, a sequence, a tuple or a map being written.
pub struct Compound<'a> {
    rec: &'a mut Record,
    at: Key,
    depth: usize,
    /// For a struct or variant: its type and variant.
    owner: (String, String),
    is_enum: bool,
    kinds: Vec<Kind>,
    n: usize,
}

impl<'a> Probe<'a> {
    fn compound(self, owner: &str, variant: &str, is_enum: bool, kinds: Vec<Kind>) -> Compound<'a> {
        Compound { rec: self.rec, at: self.at, depth: self.depth, owner: (owner.into(), variant.into()), is_enum, kinds, n: 0 }
    }
}

macro_rules! leaf {
    ($($f:ident: $t:ty => $k:expr;)*) => {
        $(fn $f(self, _v: $t) -> Result<Kind, Error> { Ok($k) })*
    };
}

impl<'a> ser::Serializer for Probe<'a> {
    type Ok = Kind;
    type Error = Error;
    type SerializeSeq = Compound<'a>;
    type SerializeTuple = Compound<'a>;
    type SerializeTupleStruct = Compound<'a>;
    type SerializeTupleVariant = Compound<'a>;
    type SerializeMap = Compound<'a>;
    type SerializeStruct = Compound<'a>;
    type SerializeStructVariant = Compound<'a>;

    leaf! {
        serialize_bool: bool => Kind::Bool;
        serialize_u8: u8 => Kind::U8;
        serialize_u16: u16 => Kind::Int("u16");
        serialize_u32: u32 => Kind::Int("u32");
        serialize_u64: u64 => Kind::Int("u64");
        serialize_u128: u128 => Kind::Int("u128");
        serialize_i8: i8 => Kind::Int("i8");
        serialize_i16: i16 => Kind::Int("i16");
        serialize_i32: i32 => Kind::Int("i32");
        serialize_i64: i64 => Kind::Int("i64");
        serialize_i128: i128 => Kind::Int("i128");
        serialize_f32: f32 => Kind::Float("f32");
        serialize_f64: f64 => Kind::Float("f64");
        serialize_bytes: &[u8] => Kind::Bytes;
        serialize_unit_struct: &'static str => Kind::Unit;
    }

    fn serialize_char(self, v: char) -> Result<Kind, Error> {
        self.rec.rows.entry(self.at.clone()).or_default().strs.insert(v.to_string());
        Ok(Kind::Char)
    }

    fn serialize_str(self, v: &str) -> Result<Kind, Error> {
        self.rec.rows.entry(self.at.clone()).or_default().strs.insert(v.to_string());
        if DOCS.iter().any(|d| self.at.is(*d)) {
            self.rec.document(&self.at, v);
        }
        Ok(Kind::Str)
    }

    fn serialize_none(self) -> Result<Kind, Error> {
        Ok(Kind::Opt(Box::new(Kind::Unseen)))
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Kind, Error> {
        Ok(Kind::Opt(Box::new(value.serialize(self)?)))
    }

    fn serialize_unit(self) -> Result<Kind, Error> {
        Ok(Kind::Unit)
    }

    fn serialize_unit_variant(self, name: &'static str, _: u32, _: &'static str) -> Result<Kind, Error> {
        Ok(Kind::Enum(name.into()))
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, value: &T) -> Result<Kind, Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(self, name: &'static str, _: u32, variant: &'static str, value: &T) -> Result<Kind, Error> {
        // A Result is part of the field that holds it: its arms are `<field>.Ok` and `<field>.Err`.
        let key = match name {
            "Result" => Key { field: format!("{}.{variant}", self.at.field), ..self.at.clone() },
            _ => Key::new(name, variant, "0"),
        };
        self.rec.field(key, value)?;
        Ok(Kind::Enum(name.into()))
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Compound<'a>, Error> {
        Ok(self.compound("", "", false, vec![Kind::Unseen]))
    }

    fn serialize_tuple(self, _: usize) -> Result<Compound<'a>, Error> {
        Ok(self.compound("", "", false, Vec::new()))
    }

    fn serialize_tuple_struct(self, name: &'static str, _: usize) -> Result<Compound<'a>, Error> {
        Ok(self.compound(name, "-", false, Vec::new()))
    }

    fn serialize_tuple_variant(self, name: &'static str, _: u32, variant: &'static str, _: usize) -> Result<Compound<'a>, Error> {
        Ok(self.compound(name, variant, true, Vec::new()))
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Compound<'a>, Error> {
        Ok(self.compound("", "", false, vec![Kind::Unseen, Kind::Unseen]))
    }

    fn serialize_struct(self, name: &'static str, _: usize) -> Result<Compound<'a>, Error> {
        Ok(self.compound(name, "-", false, Vec::new()))
    }

    fn serialize_struct_variant(self, name: &'static str, _: u32, variant: &'static str, _: usize) -> Result<Compound<'a>, Error> {
        Ok(self.compound(name, variant, true, Vec::new()))
    }
}

impl Compound<'_> {
    /// An element of a sequence or map, one level deeper in the same field.
    fn element<T: Serialize + ?Sized>(&mut self, slot: usize, value: &T) -> Result<(), Error> {
        let k = value.serialize(Probe { rec: &mut *self.rec, at: self.at.clone(), depth: self.depth + 1 })?;
        self.kinds[slot] = std::mem::replace(&mut self.kinds[slot], Kind::Unseen).merge(k);
        Ok(())
    }

    /// A named field of a struct or variant (an internally tagged enum's tag sets the variant).
    fn named<T: Serialize + ?Sized>(&mut self, key: &str, value: &T) -> Result<(), Error> {
        let (owner, variant) = &self.owner;
        if TAGS.contains(&(owner.as_str(), key)) {
            let tag = serde_json::to_value(value).map_err(ser::Error::custom)?;
            let tag = tag.as_str().ok_or_else(|| Error(format!("{owner}.{key} is not a string")))?.to_string();
            self.rec.note(&Key::new(owner, "-", key), Kind::Tag);
            self.owner.1 = tag;
            self.is_enum = true;
            return Ok(());
        }
        self.rec.field(Key::new(owner, variant, key), value)
    }

    fn named_end(self) -> Result<Kind, Error> {
        Ok(if self.is_enum { Kind::Enum(self.owner.0) } else { Kind::Struct(self.owner.0) })
    }

    fn positional<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        let i = self.n.to_string();
        self.n += 1;
        self.named(&i, value)
    }
}

impl ser::SerializeSeq for Compound<'_> {
    type Ok = Kind;
    type Error = Error;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.n += 1;
        self.element(0, value)
    }
    fn end(mut self) -> Result<Kind, Error> {
        self.rec.note_len(&self.at, self.depth, self.n);
        Ok(Kind::Seq(Box::new(self.kinds.remove(0))))
    }
}

impl ser::SerializeTuple for Compound<'_> {
    type Ok = Kind;
    type Error = Error;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        let k = value.serialize(Probe { rec: &mut *self.rec, at: self.at.clone(), depth: self.depth })?;
        self.kinds.push(k);
        Ok(())
    }
    fn end(self) -> Result<Kind, Error> {
        Ok(Kind::Tuple(self.kinds))
    }
}

impl ser::SerializeTupleStruct for Compound<'_> {
    type Ok = Kind;
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.positional(value)
    }
    fn end(self) -> Result<Kind, Error> {
        self.named_end()
    }
}

impl ser::SerializeTupleVariant for Compound<'_> {
    type Ok = Kind;
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.positional(value)
    }
    fn end(self) -> Result<Kind, Error> {
        self.named_end()
    }
}

impl ser::SerializeMap for Compound<'_> {
    type Ok = Kind;
    type Error = Error;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        self.n += 1;
        self.element(0, key)
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.element(1, value)
    }
    fn end(mut self) -> Result<Kind, Error> {
        self.rec.note_len(&self.at, self.depth, self.n);
        let v = self.kinds.remove(1);
        Ok(Kind::Map(Box::new(self.kinds.remove(0)), Box::new(v)))
    }
}

impl ser::SerializeStruct for Compound<'_> {
    type Ok = Kind;
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<(), Error> {
        self.named(key, value)
    }
    fn end(self) -> Result<Kind, Error> {
        self.named_end()
    }
}

impl ser::SerializeStructVariant for Compound<'_> {
    type Ok = Kind;
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<(), Error> {
        self.named(key, value)
    }
    fn end(self) -> Result<Kind, Error> {
        self.named_end()
    }
}

// ---- the census -------------------------------------------------------------------

/// One line of the census.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub kind: Kind,
    pub class: String,
    pub reviewed: bool,
}

/// The committed census: its comment header and one line per field.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Census {
    pub header: Vec<String>,
    pub lines: BTreeMap<Key, Line>,
}

impl Census {
    /// `<key> <kind> <class> [reviewed]` per line; `#` lines are comments.
    pub fn parse(text: &str) -> Result<Census, String> {
        let mut c = Census::default();
        for (n, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.starts_with('#') || line.is_empty() {
                if c.lines.is_empty() {
                    c.header.push(raw.to_string());
                }
                continue;
            }
            let at = |e: String| format!("egress_census.txt:{}: {e}", n + 1);
            let words: Vec<&str> = line.split_whitespace().collect();
            let (key, kind, class, reviewed) = match words[..] {
                [k, kind, class] => (k, kind, class, false),
                [k, kind, class, "reviewed"] => (k, kind, class, true),
                _ => return Err(at(format!("{line:?}: expected `<field> <kind> <class> [reviewed]`"))),
            };
            let key = Key::parse(key).map_err(at)?;
            let kind = Kind::parse(kind).map_err(at)?;
            if c.lines.insert(key.clone(), Line { kind, class: class.into(), reviewed }).is_some() {
                return Err(at(format!("{key} is listed twice")));
            }
        }
        Ok(c)
    }

    pub fn read() -> Census {
        let path = census_path();
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        Census::parse(&text).unwrap_or_else(|e| panic!("{e}"))
    }

    /// The census as a file, columns aligned.
    pub fn text(&self) -> String {
        let w0 = self.lines.keys().map(|k| k.to_string().len()).max().unwrap_or(0);
        let w1 = self.lines.values().map(|l| l.kind.to_string().len()).max().unwrap_or(0);
        let mut out: String = self.header.iter().map(|h| format!("{h}\n")).collect();
        for (k, l) in &self.lines {
            let row = format!("{:w0$}  {:w1$}  {}{}", k.to_string(), l.kind.to_string(), l.class, if l.reviewed { "  reviewed" } else { "" });
            out.push_str(row.trim_end());
            out.push('\n');
        }
        out
    }

    /// The census for what `rec` recorded: a field kept keeps its class and
    /// review; a new one gets the class its kind leaves no choice about (a
    /// number, a flag, an enum, a struct), or `?`, which fails until it is
    /// classed by hand. `reviewed` is never added.
    pub fn blessed(&self, rec: &Record) -> Census {
        let lines = rec
            .rows
            .iter()
            .map(|(k, seen)| {
                let kind = seen.kind.clone().unwrap_or(Kind::Unseen);
                let line = match self.lines.get(k) {
                    Some(old) => Line { kind, ..old.clone() },
                    None => Line { class: kind.obvious_class(), kind, reviewed: false },
                };
                (k.clone(), line)
            })
            .collect();
        Census { header: self.header.clone(), lines }
    }
}

/// A class, read.
#[derive(Debug, Default)]
struct Class {
    base: Vec<String>,
    text: Option<String>,
    seqs: Vec<usize>,
}

/// The longest fixed array a field may be (a bounding box is 4, a pose 3) [D].
pub const MAX_TUPLE: usize = 16;

const BASES: [&str; 5] = ["num", "bool", "enum", "struct", "unit"];
const TEXTS: [&str; 8] = ["id≤128", "hex64", "hex16", "sig86", "text≤T", "doc:sitemap", "blob:surfaces", "blob:occupancy"];

fn read_class(class: &str) -> Result<Class, String> {
    let mut c = Class::default();
    for t in class.split(',') {
        if let Some(name) = t.strip_prefix("seq≤") {
            c.seqs.push(bound(name).ok_or_else(|| format!("no bound {name:?}"))?);
        } else if TEXTS.contains(&t) {
            if c.text.replace(t.into()).is_some() {
                return Err("two string classes".into());
            }
        } else if BASES.contains(&t) {
            c.base.push(t.into());
        } else {
            return Err(format!("unknown class {t:?}"));
        }
    }
    Ok(c)
}

/// What is wrong with one census line on its own: its class against its kind.
fn line_problems(key: &Key, l: &Line) -> Vec<String> {
    let mut out = Vec::new();
    let mut bad = |m: String| out.push(format!("{key}: {m}"));
    let mut leaves = Vec::new();
    l.kind.leaves(false, &mut leaves);
    if leaves.iter().any(|(k, _)| **k == Kind::Bytes) {
        bad("bytes: nothing raw leaves the device".into());
    }
    if leaves.iter().any(|(k, inside)| **k == Kind::U8 && *inside) {
        bad("a sequence of u8: nothing raw leaves the device".into());
    }
    if l.kind.widest_tuple() > MAX_TUPLE {
        bad(format!("a fixed array of {}: longer than {MAX_TUPLE}, an image could hide in it", l.kind.widest_tuple()));
    }
    if let Some((k, _)) = leaves.iter().find(|(k, _)| matches!(k, Kind::Mixed(_) | Kind::Unseen)) {
        bad(format!("written two ways or never seen: {k}"));
    }
    if key.looks_like_an_image() && !l.reviewed {
        bad(format!("its name looks like an image ({}): class it and mark it `reviewed`", IMAGE_WORDS.join("|")));
    }
    let c = match read_class(&l.class) {
        Ok(c) => c,
        Err(e) => {
            bad(format!("class {:?}: {e}", l.class));
            return out;
        }
    };
    let strings = leaves.iter().any(|(k, _)| matches!(k, Kind::Str | Kind::Char));
    let depth = l.kind.seq_depth();
    match (strings, &c.text) {
        (true, None) => bad("strings need a string class".into()),
        (false, Some(t)) => bad(format!("{t} on a field without strings")),
        _ => {}
    }
    if (depth > 0) != !c.seqs.is_empty() || c.seqs.len() > depth {
        bad(format!("{depth} level(s) of sequence need 1 to {depth} seq≤ bounds, the class has {}", c.seqs.len()));
    }
    let has = |b: &str| {
        leaves.iter().any(|(k, _)| match b {
            "num" => matches!(k, Kind::U8 | Kind::Int(_) | Kind::Float(_)),
            "bool" => **k == Kind::Bool,
            "enum" => matches!(k, Kind::Enum(_) | Kind::Tag),
            "struct" => matches!(k, Kind::Struct(_)),
            _ => **k == Kind::Unit,
        })
    };
    match (&c.base[..], strings || depth > 0) {
        ([b], false) if has(b) => {}
        ([], true) => {}
        (b, _) => bad(format!("class {b:?}: a field without strings or sequences has one of num|bool|enum|struct|unit, as its kind says")),
    }
    let doc = DOCS.iter().any(|d| key.is(*d));
    if doc != (c.text.as_deref() == Some("doc:sitemap")) {
        bad("doc:sitemap is the class of exactly the site-map documents (census.rs DOCS)".into());
    }
    for &(owner, variant, field, blob) in BLOBS {
        if key.is((owner, variant, field)) != (c.text.as_deref() == Some(blob)) {
            bad(format!("{blob} is the class of exactly {owner}.{field}"));
        }
    }
    out
}

/// A value that breaks its string class.
fn string_problem(class: &str, s: &str) -> Option<String> {
    let hex = |n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let ok = match class {
        "id≤128" => !s.is_empty() && s.len() <= vigil_contract::MAX_COMMAND_ID_BYTES && s.bytes().all(|b| (0x20..0x7f).contains(&b)),
        "hex64" => hex(64),
        "hex16" => hex(16),
        "sig86" => s.len() == 86 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        "text≤T" => s.len() <= bound("T").unwrap(),
        // Checked as a whole when it was recorded (Record::document, blobs_decode).
        _ => true,
    };
    (!ok).then(|| format!("{} bytes {:?} is not {class}", s.len(), s.chars().take(60).collect::<String>()))
}

/// Every way `rec` breaks `census`. `exact`: the recorded fields must be the
/// census's (the fixtures); otherwise they must be among them (a real stream,
/// the corpus), with kinds that fit.
pub fn problems(rec: &Record, census: &Census, exact: bool) -> Vec<String> {
    let mut out: Vec<String> = rec.errors.clone();
    for (key, seen) in &rec.rows {
        let kind = seen.kind.clone().unwrap_or(Kind::Unseen);
        let Some(line) = census.lines.get(key) else {
            out.push(format!("{key}: {kind} leaves the device and is not in the census"));
            continue;
        };
        let same = if exact { kind == line.kind } else { kind.fits(&line.kind) };
        if !same {
            out.push(format!("{key}: written as {kind}, the census says {}", line.kind));
        }
        let Ok(class) = read_class(&line.class) else { continue };
        if let Some(t) = &class.text {
            out.extend(seen.strs.iter().filter_map(|s| string_problem(t, s)).map(|p| format!("{key}: {p}")));
        }
        for (depth, n) in seen.lens.iter().enumerate() {
            let limit = class.seqs.get(depth).or(class.seqs.last()).copied().unwrap_or(0);
            if *n > limit {
                out.push(format!("{key}: a sequence of {n} at depth {depth}, over its bound {limit} ({})", line.class));
            }
        }
    }
    for (key, line) in &census.lines {
        out.extend(line_problems(key, line));
        if exact && !rec.rows.contains_key(key) {
            out.push(format!("{key}: in the census but nothing writes it"));
        }
    }
    out
}

/// The longest string and sequences each bound's fields carried, for choosing
/// the bounds: `bound → (longest, the field)`.
pub fn longest(rec: &Record, census: &Census) -> BTreeMap<String, (usize, String)> {
    let mut out: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut put = |name: String, n: usize, key: &Key| {
        let e = out.entry(name).or_insert((0, String::new()));
        if n > e.0 || e.1.is_empty() {
            *e = (n, key.to_string());
        }
    };
    for (key, seen) in &rec.rows {
        let Some(line) = census.lines.get(key) else { continue };
        let tokens: Vec<&str> = line.class.split(',').collect();
        let seqs: Vec<&str> = tokens.iter().filter_map(|t| t.strip_prefix("seq≤")).collect();
        for (depth, n) in seen.lens.iter().enumerate() {
            if let Some(name) = seqs.get(depth).or(seqs.last()) {
                put(name.to_string(), *n, key);
            }
        }
        if let Some(t) = tokens.iter().find(|t| **t == "text≤T" || **t == "id≤128") {
            put(t.to_string(), seen.strs.iter().map(String::len).max().unwrap_or(0), key);
        }
    }
    out
}

/// Check outbound values against the committed census as a real stream is
/// checked (fields among the census's, values in their classes), and panic
/// with every problem.
pub fn check_stream(what: &str, rec: &Record) {
    let census = Census::read();
    let p = problems(rec, &census, false);
    assert!(p.is_empty(), "{what} breaks the egress census (tests/egress_census.txt):\n  {}", p.join("\n  "));
    for (name, (n, key)) in longest(rec, &census) {
        println!("egress {what}: {name} longest {n} ({key})");
    }
}

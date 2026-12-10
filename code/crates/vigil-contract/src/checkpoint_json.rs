//! Contract values inside a binary checkpoint (vigil-wing `checkpoint.rs`),
//! as their own JSON: `#[serde(with = "vigil_contract::checkpoint_json")]`.
//!
//! Many contract types leave a field out of their serde form when it holds
//! its default (`skip_serializing_if`: a supine `PersonFrame::lying_side`, an
//! empty `WorldFrame::doors`, a `None` body pose). JSON carries that: the key
//! is simply absent and reads back as the default. A binary encoding that is
//! not self-describing (postcard) cannot: the field's bytes are missing and
//! every later byte is read one field off. So contract values go into a
//! checkpoint as the JSON the contract was written for.
//!
//! JSON cannot hold every value a float can: serde_json writes a NaN or an
//! infinity as `null`. So a non-finite number refuses the checkpoint, naming
//! the field it is in (its path in the contract's JSON, e.g.
//! `[0].roomLight`), and a value is carried only if it comes back from its
//! JSON exactly (the same postcard bytes before and after). Nothing is ever
//! written with a value lost.
//!
//! postcard keeps no message of a serialize error (it reports only "Serde
//! Serialization Error"), so a checkpoint's state is first walked with
//! [`check`], which names the first value that would be refused: a non-finite
//! number in a JSON-carried value, a JSON-carried value that does not come
//! back, or a field left out of its serde form anywhere outside the JSON (a
//! skipping field the state holds unwrapped, which postcard would misread).

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Walks a checkpoint's whole state as serde sees it and names the first
/// value a binary checkpoint cannot carry, by its path (`.apts[0].world.rec`);
/// `Ok` when there is none. Numbers outside the JSON-carried values are not
/// refused: postcard writes every f32 and f64 exactly, NaN and infinities too.
pub fn check<T: Serialize + ?Sized>(state: &T) -> Result<(), String> {
    let mut w = Walker { path: Vec::new(), in_json: false };
    match state.serialize(&mut w) {
        Ok(()) => Ok(()),
        Err(Walk::Skipped(path)) => Err(format!(
            "checkpoint: `{path}` is left out of its serde form here (skip_serializing_if) and postcard cannot carry that: \
             carry the value holding it with vigil_contract::checkpoint_json"
        )),
        Err(Walk::NonFinite(path)) => Err(format!("checkpoint: a NaN or infinite number at `{path}`")),
        Err(Walk::Custom(m)) => Err(format!("{m} (at `{}` in the checkpoint)", w.path.concat())),
    }
}

pub fn serialize<T: Serialize + DeserializeOwned, S: Serializer>(v: &T, s: S) -> Result<S::Ok, S::Error> {
    use serde::ser::Error;
    match v.serialize(&mut Walker { path: Vec::new(), in_json: true }) {
        Err(Walk::NonFinite(path)) => {
            let at = if path.is_empty() { "the value itself".to_string() } else { format!("`{path}`") };
            return Err(S::Error::custom(format!(
                "checkpoint: a NaN or infinite number at {at} in a {}: JSON cannot carry it",
                std::any::type_name::<T>()
            )));
        }
        // The value's own serialize refused: serde_json below meets and reports it.
        Err(Walk::Custom(_)) | Err(Walk::Skipped(_)) | Ok(()) => {}
    }
    let json = serde_json::to_vec(v).map_err(S::Error::custom)?;
    let lost = || S::Error::custom(format!("checkpoint: a {} does not come back from its JSON as it was", std::any::type_name::<T>()));
    let back: T = serde_json::from_slice(&json).map_err(|_| lost())?;
    let (a, b) = (postcard::to_allocvec(v).map_err(S::Error::custom)?, postcard::to_allocvec(&back).map_err(S::Error::custom)?);
    if a != b {
        return Err(lost());
    }
    json.serialize(s)
}

pub fn deserialize<'de, T: DeserializeOwned, D: Deserializer<'de>>(d: D) -> Result<T, D::Error> {
    let bytes = Vec::<u8>::deserialize(d)?;
    serde_json::from_slice(&bytes).map_err(serde::de::Error::custom)
}

/// Why a walk stopped, with the path (`.field`, `[index]`, `.Variant`): a
/// non-finite number in a JSON-carried value, a field left out outside one,
/// or a value's own serialize refusing (the message it gave).
#[derive(Debug)]
enum Walk {
    NonFinite(String),
    Skipped(String),
    Custom(String),
}

impl std::fmt::Display for Walk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Walk::NonFinite(path) => write!(f, "a non-finite number at `{path}`"),
            Walk::Skipped(path) => write!(f, "`{path}` left out"),
            Walk::Custom(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Walk {}

impl serde::ser::Error for Walk {
    fn custom<M: std::fmt::Display>(m: M) -> Self {
        Walk::Custom(m.to_string())
    }
}

/// Walks a value as serde sees it, keeping the path to where it is, and
/// writes nothing. Inside a JSON-carried value (`in_json`) it stops at a NaN
/// or an infinity; outside one, at a field left out of the serde form.
struct Walker {
    path: Vec<String>,
    in_json: bool,
}

impl Walker {
    fn float(&self, x: f64) -> Result<(), Walk> {
        if !self.in_json || x.is_finite() {
            Ok(())
        } else {
            Err(Walk::NonFinite(self.path.concat()))
        }
    }

    fn at<T: Serialize + ?Sized>(&mut self, seg: String, v: &T) -> Result<(), Walk> {
        self.path.push(seg);
        v.serialize(&mut *self)?;
        self.path.pop();
        Ok(())
    }

    /// A compound value's parts; `variant` is set for an enum variant's,
    /// whose segment is taken off again at the end.
    fn part(&mut self, variant: Option<&'static str>) -> Part<'_> {
        if let Some(name) = variant {
            self.path.push(format!(".{name}"));
        }
        Part { f: self, index: 0, pop: variant.is_some(), key: None }
    }
}

/// The compound parts of a `Walker`: each element or field walked under its path segment.
struct Part<'a> {
    f: &'a mut Walker,
    index: usize,
    pop: bool,
    /// The map key just walked, as JSON (`"apt-1"`): its value's path segment.
    key: Option<String>,
}

impl Part<'_> {
    fn next<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Walk> {
        let seg = format!("[{}]", self.index);
        self.index += 1;
        self.f.at(seg, v)
    }

    fn done(self) -> Result<(), Walk> {
        if self.pop {
            self.f.path.pop();
        }
        Ok(())
    }
}

macro_rules! seq_like {
    ($($t:ident :: $m:ident),*) => {$(
        impl serde::ser::$t for Part<'_> {
            type Ok = ();
            type Error = Walk;
            fn $m<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Walk> {
                self.next(v)
            }
            fn end(self) -> Result<(), Walk> {
                self.done()
            }
        }
    )*};
}
seq_like!(SerializeSeq::serialize_element, SerializeTuple::serialize_element, SerializeTupleStruct::serialize_field, SerializeTupleVariant::serialize_field);

impl serde::ser::SerializeMap for Part<'_> {
    type Ok = ();
    type Error = Walk;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, k: &T) -> Result<(), Walk> {
        self.key = serde_json::to_string(k).ok();
        self.f.at("[key]".into(), k)
    }
    /// A value is walked under its key (`["apt-1"]`), or its place when the
    /// key has no JSON.
    fn serialize_value<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<(), Walk> {
        match self.key.take() {
            Some(key) => {
                self.index += 1;
                self.f.at(format!("[{key}]"), v)
            }
            None => self.next(v),
        }
    }
    fn end(self) -> Result<(), Walk> {
        self.done()
    }
}

macro_rules! struct_like {
    ($($t:ident),*) => {$(
        impl serde::ser::$t for Part<'_> {
            type Ok = ();
            type Error = Walk;
            fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, v: &T) -> Result<(), Walk> {
                self.f.at(format!(".{key}"), v)
            }
            /// A `skip_serializing_if` field holding its default: JSON leaves
            /// the key out and reads the default back; postcard cannot.
            fn skip_field(&mut self, key: &'static str) -> Result<(), Walk> {
                if self.f.in_json {
                    Ok(())
                } else {
                    Err(Walk::Skipped(format!("{}.{key}", self.f.path.concat())))
                }
            }
            fn end(self) -> Result<(), Walk> {
                self.done()
            }
        }
    )*};
}
struct_like!(SerializeStruct, SerializeStructVariant);

impl<'a> Serializer for &'a mut Walker {
    type Ok = ();
    type Error = Walk;
    type SerializeSeq = Part<'a>;
    type SerializeTuple = Part<'a>;
    type SerializeTupleStruct = Part<'a>;
    type SerializeTupleVariant = Part<'a>;
    type SerializeMap = Part<'a>;
    type SerializeStruct = Part<'a>;
    type SerializeStructVariant = Part<'a>;

    fn serialize_bool(self, _: bool) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_i8(self, _: i8) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_i16(self, _: i16) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_i32(self, _: i32) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_i64(self, _: i64) -> Result<(), Walk> {
        Ok(())
    }
    // serde's default refuses the 128-bit integers; a random stream's word
    // position (vigil-sim RngState) is a u128.
    fn serialize_i128(self, _: i128) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_u128(self, _: u128) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_u8(self, _: u8) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_u16(self, _: u16) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_u32(self, _: u32) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_u64(self, _: u64) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_f32(self, x: f32) -> Result<(), Walk> {
        self.float(x as f64)
    }
    fn serialize_f64(self, x: f64) -> Result<(), Walk> {
        self.float(x)
    }
    fn serialize_char(self, _: char) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_str(self, _: &str) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_bytes(self, _: &[u8]) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_none(self) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_some<T: Serialize + ?Sized>(self, v: &T) -> Result<(), Walk> {
        v.serialize(self)
    }
    fn serialize_unit(self) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_unit_variant(self, _: &'static str, _: u32, _: &'static str) -> Result<(), Walk> {
        Ok(())
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, v: &T) -> Result<(), Walk> {
        v.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(self, _: &'static str, _: u32, variant: &'static str, v: &T) -> Result<(), Walk> {
        self.at(format!(".{variant}"), v)
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Part<'a>, Walk> {
        Ok(self.part(None))
    }
    fn serialize_tuple(self, _: usize) -> Result<Part<'a>, Walk> {
        Ok(self.part(None))
    }
    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Part<'a>, Walk> {
        Ok(self.part(None))
    }
    fn serialize_tuple_variant(self, _: &'static str, _: u32, variant: &'static str, _: usize) -> Result<Part<'a>, Walk> {
        Ok(self.part(Some(variant)))
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Part<'a>, Walk> {
        Ok(self.part(None))
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Part<'a>, Walk> {
        Ok(self.part(None))
    }
    fn serialize_struct_variant(self, _: &'static str, _: u32, variant: &'static str, _: usize) -> Result<Part<'a>, Walk> {
        Ok(self.part(Some(variant)))
    }
    /// A type that serializes by its format (an address, a time) is walked
    /// in the form it is written: postcard's outside the JSON, JSON's inside.
    fn is_human_readable(&self) -> bool {
        self.in_json
    }
    // The rest of serde's Serializer is its provided methods (collect_seq,
    // collect_map, collect_str), which call the ones above.
}

#[cfg(test)]
mod tests {
    use crate::fixtures;
    use crate::frame::{AidMover, BoneRotation, DoorFrame, DuvetCover, LyingSide, WorldFrame};
    use crate::night_log::{ChannelSet, EnsuiteDoor, PendantAttempt, PendantLoss, PendantPress};
    use crate::radar_trace::{BreathingSpectrum, SpectrumEstimate};
    use crate::wing::WingFrame;
    use serde::de::DeserializeOwned;
    use serde::Serialize;
    use vigil_core::time::MonoS;

    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Wrapped<T> {
        before: u32,
        #[serde(with = "super")]
        #[serde(bound(serialize = "T: Serialize + DeserializeOwned", deserialize = "T: DeserializeOwned"))]
        value: T,
        after: bool,
    }

    /// `value` inside postcard as JSON: it decodes equal and encodes again to the same bytes.
    fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(value: T) {
        let w = Wrapped { before: 7, value, after: true };
        let bytes = postcard::to_allocvec(&w).unwrap();
        let read: Wrapped<T> = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(read, w);
        assert_eq!(postcard::to_allocvec(&read).unwrap(), bytes);
    }

    fn fixture_frames() -> Vec<WorldFrame> {
        let path = fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::APARTMENT_NIGHT);
        let rec = fixtures::read_recording(&path).unwrap_or_else(|e| panic!("{e}"));
        rec.frames.into_iter().take(20).collect()
    }

    /// The fixture night's first frames (a resident lying supine: `lying_side`
    /// left out) do not survive postcard as they are, and do as JSON inside it.
    #[test]
    fn contract_frames_survive_a_binary_checkpoint_only_as_json() {
        let frames = fixture_frames();
        assert!(frames.iter().flat_map(|f| &f.people).any(|p| p.lying_side == LyingSide::Supine), "a supine resident in the frames");
        let plain = postcard::to_allocvec(&frames).unwrap();
        let back: Result<Vec<WorldFrame>, _> = postcard::from_bytes(&plain);
        assert!(back.map_or(true, |b| b != frames), "postcard alone gave the frames back: the skipped fields are no hazard any more");
        round_trip(frames);
    }

    /// Every skipping field in both forms, left out (its default) and present:
    /// each value decodes equal and encodes again to the same bytes.
    #[test]
    fn every_skipping_field_round_trips_absent_and_present() {
        let base = fixture_frames().remove(0);
        assert!(!base.people.is_empty() && !base.objects.is_empty(), "the fixture frame has a person and an object");
        let mut present = base.clone();
        {
            let p = &mut present.people[0];
            p.lying_side = LyingSide::Left;
            p.duvet = DuvetCover::Hips;
            let body = p.body.get_or_insert_with(|| base.people.iter().find_map(|q| q.body.clone()).expect("a body pose in the fixture"));
            body.overrides.push(BoneRotation { bone: "upperarm_l".into(), rotation: [0.0, 0.1, 0.0, 0.995] });
        }
        present.objects[0].moved_by = Some(AidMover::Carer);
        present.doors.push(DoorFrame { id: "door-bath".into(), open_rad: 1.2 });
        present.robot.lidar = vec![1200, 0, 3150];
        let mut absent = base.clone();
        for p in &mut absent.people {
            p.lying_side = LyingSide::Supine;
            p.duvet = DuvetCover::Auto;
            p.body = None;
        }
        for o in &mut absent.objects {
            o.moved_by = None;
        }
        absent.doors.clear();
        absent.robot.lidar.clear();
        round_trip(vec![present, absent]);

        let wing = |doors| WingFrame { t: 2.5, people: Vec::new(), robots: Vec::new(), objects: Vec::new(), doors };
        round_trip(vec![wing(vec![DoorFrame { id: "apt-1/door-bath".into(), open_rad: 0.4 }]), wing(Vec::new())]);

        let attempt = |rx_dbm, channel_set, lost, acked| PendantAttempt { t: 10.0, rx_dbm, offset_hz: -812.5, channel_set, lost, acked };
        round_trip(vec![
            PendantPress {
                t: 10.0,
                counter: 41,
                ensuite_door: EnsuiteDoor::Open,
                channel_set: ChannelSet::Open,
                attempts: Vec::new(),
                heard_t: None,
                acked_t: None,
                gave_up_t: None,
            },
            PendantPress {
                t: 10.0,
                counter: 42,
                ensuite_door: EnsuiteDoor::PartOpen,
                channel_set: ChannelSet::PerCellWorse,
                attempts: vec![
                    attempt(None, None, Some(PendantLoss::Power), false),
                    attempt(Some(-71.5), Some(ChannelSet::Closed), None, true),
                ],
                heard_t: Some(10.01),
                acked_t: Some(10.04),
                gave_up_t: Some(610.0),
            },
        ]);
        let estimate = SpectrumEstimate { rate_bpm: 14.2, quality: 0.8, echo_snr_db: 21.0, motion_snr_db: 9.5, flag: "ok".into() };
        round_trip(vec![
            BreathingSpectrum { t: 30.0, freq_hz0: 0.1, df_hz: 0.0125, psd: vec![0.1, 0.4, 0.2], estimate: None },
            BreathingSpectrum { t: 30.0, freq_hz0: 0.1, df_hz: 0.0125, psd: vec![0.1, 0.4, 0.2], estimate: Some(estimate) },
        ]);
    }

    /// A NaN or an infinity, which JSON writes as null, refuses the checkpoint
    /// by the field it is in (its path in the value's JSON, and the value's in
    /// the state); nothing is written.
    #[test]
    fn a_non_finite_number_is_refused_by_name_not_written_as_null() {
        fn refused<T: Serialize + DeserializeOwned>(value: T, names: &[&str]) {
            let w = Wrapped { before: 1, value, after: false };
            let e = super::check(&w).expect_err("check passed a non-finite number");
            assert!(e.contains("NaN or infinite"), "{e}");
            for name in names {
                assert!(e.contains(name), "{e}: does not name {name}");
            }
            assert!(postcard::to_allocvec(&w).is_err(), "postcard wrote the value with a non-finite number in it");
        }
        let mut frame = fixture_frames().remove(0);
        frame.room_light = f32::NAN;
        refused(vec![frame], &["`[0].roomLight`", "`.value`"]);
        let spectrum = BreathingSpectrum { t: 30.0, freq_hz0: 0.1, df_hz: 0.0125, psd: vec![0.2, f32::INFINITY], estimate: None };
        refused(spectrum, &["`.psd[1]`", "`.value`"]);
        refused(Some(f32::NEG_INFINITY), &["the value itself", "`.value`"]);
    }

    /// A field left out of its serde form outside the JSON (which postcard
    /// would misread) is refused by its path; inside the JSON it is carried.
    /// A non-finite number outside the JSON is postcard's to write exactly.
    #[test]
    fn a_left_out_field_outside_the_json_is_refused_by_name() {
        #[derive(serde::Serialize)]
        struct Bare {
            frames: Vec<WorldFrame>,
            gain: f64,
        }
        let mut frames = fixture_frames();
        frames[0].people[0].lying_side = LyingSide::Supine;
        let e = super::check(&Bare { frames: frames.clone(), gain: 1.0 }).expect_err("a left-out field passed");
        assert!(e.contains("`.frames[0].people[0].lyingSide`") && e.contains("skip_serializing_if"), "{e}");
        assert_eq!(super::check(&Wrapped { before: 0, value: frames, after: true }), Ok(()));
        assert_eq!(super::check(&Bare { frames: Vec::new(), gain: f64::NAN }), Ok(()));
    }

    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct UnitStruct;
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Newtype(f64);
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    enum Kind {
        Unit,
        New(f64),
        Pair(u8, f64),
        Named { x: f64 },
    }
    /// Written with serialize_bytes, read back as a sequence of bytes (postcard's form for both).
    #[derive(PartialEq, Debug)]
    struct Bytes(Vec<u8>);
    impl Serialize for Bytes {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_bytes(&self.0)
        }
    }
    impl<'de> serde::Deserialize<'de> for Bytes {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            Ok(Bytes(Vec::<u8>::deserialize(d)?))
        }
    }
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Every {
        /// As a ChaCha8 stream's word position (vigil-sim RngState) is.
        word_pos: u128,
        signed: i128,
        small: (i8, i16, i32, i64, u8, u16, u32, u64, f32, bool),
        c: char,
        text: String,
        bytes: Bytes,
        map: std::collections::BTreeMap<String, f64>,
        unit: (),
        unit_struct: UnitStruct,
        newtype: Newtype,
        maybe: Option<f64>,
        /// A node time (vigil-core MonoS: f64 seconds, serde-transparent), as the World's
        /// episode updates and the care node's timers carry it.
        time: MonoS,
        kinds: Vec<Kind>,
    }

    fn every(kinds: Vec<Kind>, x: f64) -> Every {
        Every {
            word_pos: u128::MAX - 7,
            signed: i128::MIN + 3,
            small: (-1, -2, -3, -4, 5, 6, 7, 8, x as f32, true),
            c: 'ø',
            text: "apt-1".into(),
            bytes: Bytes(vec![0, 255, 7]),
            map: [("apt-1".to_string(), x), ("apt-2".to_string(), 2.0)].into(),
            unit: (),
            unit_struct: UnitStruct,
            newtype: Newtype(x),
            maybe: Some(x),
            time: MonoS::new(x),
            kinds,
        }
    }

    /// The walk takes every form serde has, so `check` refuses only what it
    /// names: the 128-bit integers, a char, bytes, a map, tuples, a unit and
    /// a unit struct, a newtype, a MonoS node time and every kind of enum variant pass, and go
    /// through postcard and back to the same bytes. Inside the JSON a
    /// non-finite number is named through each of them.
    #[test]
    fn the_walk_takes_every_serde_form() {
        let all_kinds = || vec![Kind::Unit, Kind::New(1.5), Kind::Pair(3, 2.5), Kind::Named { x: 0.25 }];
        for x in [0.5, f64::NAN, f64::INFINITY] {
            // Outside the JSON every number is postcard's to write, a NaN or an infinity too.
            let value = every(all_kinds(), x);
            assert_eq!(super::check(&value), Ok(()), "x = {x}");
            let bytes = postcard::to_allocvec(&value).unwrap();
            let back: Every = postcard::from_bytes(&bytes).unwrap();
            assert_eq!(postcard::to_allocvec(&back).unwrap(), bytes, "x = {x}");
        }
        round_trip(every(all_kinds(), 0.5));
        let named = |value: Every, path: &str| {
            let e = super::check(&Wrapped { before: 0, value, after: true }).expect_err("a non-finite number passed");
            assert!(e.contains(path), "{e}: does not name {path}");
        };
        let finite = || every(all_kinds(), 0.5);
        named(every(vec![Kind::New(f64::INFINITY)], 0.5), "`.kinds[0].New`");
        named(every(vec![Kind::Pair(1, f64::NAN)], 0.5), "`.kinds[0].Pair[1]`");
        named(every(vec![Kind::Named { x: f64::NAN }], 0.5), "`.kinds[0].Named.x`");
        named(Every { newtype: Newtype(f64::NAN), ..finite() }, "`.newtype`");
        named(Every { maybe: Some(f64::NEG_INFINITY), ..finite() }, "`.maybe`");
        named(Every { time: MonoS::new(f64::NAN), ..finite() }, "`.time`");
        named(Every { small: (0, 0, 0, 0, 0, 0, 0, 0, f32::NAN, false), ..finite() }, "`.small[8]`");
        named(Every { map: [("apt-2".to_string(), f64::NAN)].into(), ..finite() }, r#"`.map["apt-2"]`"#);
    }
}

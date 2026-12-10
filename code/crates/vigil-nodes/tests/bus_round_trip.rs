//! Every message the product's processes exchange survives the bus's own
//! encoding: vigil-ipc's codec between the runtime, the gateway and the node
//! processes (MsgSend on QNX), and the gateway's TCP framing (vigil-link wire)
//! for the host's envelopes. Both are postcard, which is not self-describing: a
//! field the serializer skips (serde `skip_serializing_if`) shifts every byte
//! after it, and the in-process bus (LocalBus) never serialises, so only this
//! catches it (805c008's PerceivedObject.position_error_m broke every camera
//! frame over the bus that way).
//!
//! The values come from [`Sample`], a deserializer that makes one value of the
//! message type for any variant asked: every top-level variant in serde's own
//! list of them (so a new variant is covered without editing this file), each
//! with every Option field Some, then each Option field None in turn, then
//! every Option None, then every sequence and map empty (where a
//! `skip_serializing_if = "Vec::is_empty"` or a predicate of its own would
//! skip), and with nested enums at their first and at their last variant
//! (Result: Ok, then Err). Strings are 16 hex digits (what vigil_core::hex_u64
//! needs); sequences otherwise hold 2 elements, maps 1.
//!
//! Its blind spot: a skip shows only when a sample holds the value its
//! predicate skips, and the samples hold None, empty sequences and maps, and
//! enums at their first or last variant, but bools only true and numbers only
//! fixed non-zero values. So `every_skip_predicate_on_a_bus_type_is_one_the_sampler_exercises`
//! refuses any predicate outside `EXERCISED` on a type the messages reach.

use serde::de::{self, DeserializeOwned, DeserializeSeed, EnumAccess, IntoDeserializer, MapAccess, SeqAccess, VariantAccess, Visitor};
use serde::Serialize;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fmt::Debug;
use std::path::Path;
use vigil_contract::{DuvetCover, LyingSide};
use vigil_nodes::msg::{CareRep, CareReq, CeilingRep, CeilingReq, HostRep, HostReq, RobotRep, RobotReq};
use vigil_nodes::node::{Envelope, EnvelopeRep};
use vigil_nodes::serve::BadRequest;

#[derive(Debug)]
struct Error(String);
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl de::Error for Error {
    fn custom<T: std::fmt::Display>(msg: T) -> Self {
        Error(msg.to_string())
    }
}

/// What one sample is made of.
#[derive(Clone, Copy, Debug)]
struct Plan {
    /// The top-level enum's variant, by serde's index.
    variant: usize,
    /// The Option fields, in the order the value is built: which one is None.
    none_at: Option<usize>,
    /// Every Option None.
    all_none: bool,
    /// Every sequence and map empty (a `skip_serializing_if = "Vec::is_empty"`
    /// or a predicate of its own would skip there).
    empty: bool,
    /// Nested enums at their last variant, else at their first.
    nested_last: bool,
}

/// Shared while one sample is built.
struct State {
    plan: Plan,
    /// Option fields met so far.
    options: Cell<usize>,
    /// The top-level enum's variants, as serde lists them.
    variants: Cell<&'static [&'static str]>,
}

/// Nested values deeper than this get empty sequences and None, so recursive
/// types (HostReq::Batch, HostRep::Once) end.
const MAX_DEPTH: usize = 12;

thread_local! {
    /// Every struct and enum the sampler has built on this thread, by serde's
    /// name for it: the types the sampled messages reach.
    static REACHED: RefCell<BTreeSet<&'static str>> = const { RefCell::new(BTreeSet::new()) };
}

fn reached(name: &'static str) {
    REACHED.with(|r| r.borrow_mut().insert(name));
}

#[derive(Clone, Copy)]
struct Sample<'s> {
    state: &'s State,
    depth: usize,
}

impl<'s> Sample<'s> {
    fn child(self) -> Self {
        Sample { state: self.state, depth: self.depth + 1 }
    }
    fn deep(self) -> bool {
        self.depth > MAX_DEPTH
    }
}

/// `n` elements, each a sample.
struct Elements<'s> {
    gen: Sample<'s>,
    left: usize,
}

impl<'de> SeqAccess<'de> for Elements<'_> {
    type Error = Error;
    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, Error> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        seed.deserialize(self.gen.child()).map(Some)
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.left)
    }
}

impl<'de> MapAccess<'de> for Elements<'_> {
    type Error = Error;
    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Error> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        seed.deserialize(self.gen.child()).map(Some)
    }
    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        seed.deserialize(self.gen.child())
    }
}

/// One variant of an enum, its content a sample.
struct Variant<'s> {
    gen: Sample<'s>,
    index: u32,
}

impl<'de, 's> EnumAccess<'de> for Variant<'s> {
    type Error = Error;
    type Variant = Sample<'s>;
    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Sample<'s>), Error> {
        let v = seed.deserialize(IntoDeserializer::<'de, Error>::into_deserializer(self.index))?;
        Ok((v, self.gen.child()))
    }
}

impl<'de> VariantAccess<'de> for Sample<'_> {
    type Error = Error;
    fn unit_variant(self) -> Result<(), Error> {
        Ok(())
    }
    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(self)
    }
    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(Elements { gen: self, left: len })
    }
    fn struct_variant<V: Visitor<'de>>(self, fields: &'static [&'static str], visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(Elements { gen: self, left: fields.len() })
    }
}

impl<'de> de::Deserializer<'de> for Sample<'_> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(Error("a type asks for deserialize_any: it cannot cross postcard, which is not self-describing".into()))
    }
    fn deserialize_bool<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_bool(true)
    }
    fn deserialize_i8<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_i8(-3)
    }
    fn deserialize_i16<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_i16(-300)
    }
    fn deserialize_i32<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_i32(-70_000)
    }
    fn deserialize_i64<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_i64(-5_000_000_000)
    }
    fn deserialize_u8<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_u8(3)
    }
    fn deserialize_u16<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_u16(300)
    }
    fn deserialize_u32<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_u32(70_000)
    }
    fn deserialize_u64<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_u64(5_000_000_000)
    }
    fn deserialize_f32<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_f32(1.5)
    }
    fn deserialize_f64<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_f64(2.25)
    }
    fn deserialize_char<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_char('v')
    }
    fn deserialize_str<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_str("0123456789abcdef")
    }
    fn deserialize_string<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_string("0123456789abcdef".into())
    }
    fn deserialize_bytes<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_bytes(&[1, 2, 3])
    }
    fn deserialize_byte_buf<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_byte_buf(vec![1, 2, 3])
    }
    fn deserialize_option<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        let at = self.state.options.get();
        self.state.options.set(at + 1);
        let plan = self.state.plan;
        if plan.all_none || plan.none_at == Some(at) || self.deep() {
            v.visit_none()
        } else {
            v.visit_some(self.child())
        }
    }
    fn deserialize_unit<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_unit()
    }
    fn deserialize_unit_struct<V: Visitor<'de>>(self, name: &'static str, v: V) -> Result<V::Value, Error> {
        reached(name);
        v.visit_unit()
    }
    fn deserialize_newtype_struct<V: Visitor<'de>>(self, name: &'static str, v: V) -> Result<V::Value, Error> {
        reached(name);
        v.visit_newtype_struct(self.child())
    }
    fn deserialize_seq<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_seq(Elements { gen: self, left: if self.deep() || self.state.plan.empty { 0 } else { 2 } })
    }
    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, v: V) -> Result<V::Value, Error> {
        v.visit_seq(Elements { gen: self, left: len })
    }
    fn deserialize_tuple_struct<V: Visitor<'de>>(self, name: &'static str, len: usize, v: V) -> Result<V::Value, Error> {
        reached(name);
        v.visit_seq(Elements { gen: self, left: len })
    }
    fn deserialize_map<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_map(Elements { gen: self, left: if self.deep() || self.state.plan.empty { 0 } else { 1 } })
    }
    fn deserialize_struct<V: Visitor<'de>>(self, name: &'static str, fields: &'static [&'static str], v: V) -> Result<V::Value, Error> {
        reached(name);
        v.visit_seq(Elements { gen: self, left: fields.len() })
    }
    fn deserialize_enum<V: Visitor<'de>>(self, name: &'static str, variants: &'static [&'static str], v: V) -> Result<V::Value, Error> {
        reached(name);
        let plan = self.state.plan;
        let index = if self.depth == 0 {
            self.state.variants.set(variants);
            plan.variant.min(variants.len() - 1)
        } else if plan.nested_last && !self.deep() {
            variants.len() - 1
        } else {
            0
        };
        v.visit_enum(Variant { gen: self, index: index as u32 })
    }
    fn deserialize_identifier<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(Error("identifiers are not sampled: variants go by index".into()))
    }
    fn deserialize_ignored_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_unit()
    }
    fn is_human_readable(&self) -> bool {
        false
    }
}

/// One sample of `T` for `plan`, the top-level enum's variant names, and how
/// many Option fields it holds.
fn sample<T: DeserializeOwned>(plan: Plan) -> (T, &'static [&'static str], usize) {
    let state = State { plan, options: Cell::new(0), variants: Cell::new(&[]) };
    let v = T::deserialize(Sample { state: &state, depth: 0 }).unwrap_or_else(|e| panic!("{}: {plan:?}: {e}", std::any::type_name::<T>()));
    (v, state.variants.get(), state.options.get())
}

/// Every sample of `T`: each of its variants (one, for a struct such as CareRep)
/// × the Option and sequence plans × the nested-enum plans.
fn samples<T: DeserializeOwned + Debug>() -> Vec<(String, T)> {
    let (_, variants, _) = sample::<T>(Plan { variant: 0, none_at: None, all_none: false, empty: false, nested_last: false });
    let names: Vec<&str> = if variants.is_empty() { vec![short::<T>()] } else { variants.to_vec() };
    let mut out = Vec::new();
    for (variant, name) in names.iter().enumerate() {
        for nested_last in [false, true] {
            let all_some = Plan { variant, none_at: None, all_none: false, empty: false, nested_last };
            let (v, _, options) = sample::<T>(all_some);
            let label = |what: String| format!("{}::{name} (nested enums at their {}; {what})", short::<T>(), if nested_last { "last" } else { "first" });
            out.push((label("every Option Some".into()), v));
            for at in 0..options {
                let (v, _, _) = sample::<T>(Plan { none_at: Some(at), ..all_some });
                out.push((label(format!("Option field {at} of {options} None")), v));
            }
            let (v, _, _) = sample::<T>(Plan { all_none: true, ..all_some });
            out.push((label("every Option None".into()), v));
            let (v, _, _) = sample::<T>(Plan { empty: true, ..all_some });
            out.push((label("every sequence and map empty".into()), v));
        }
        // The sample is the variant asked for (serde's index and name agree with Debug's).
        let (v, _, _) = sample::<T>(Plan { variant, none_at: None, all_none: false, empty: false, nested_last: false });
        let debug = format!("{v:?}");
        assert!(debug.starts_with(name), "{}: variant {variant} is {name}, the sample is {debug}", short::<T>());
    }
    out
}

fn short<T>() -> &'static str {
    std::any::type_name::<T>().rsplit("::").next().unwrap_or("?")
}

/// Every failure of `samples` through `encode`/`decode`, as lines.
fn failures<T: Serialize + DeserializeOwned + PartialEq + Debug>(
    codec: &str,
    samples: &[(String, T)],
    round_trip: impl Fn(&T) -> Result<T, String>,
) -> Vec<String> {
    samples
        .iter()
        .filter_map(|(label, v)| match round_trip(v) {
            Ok(back) if back == *v => None,
            Ok(back) => Some(format!("{codec}: {label}: reads back as {back:?}")),
            Err(e) => Some(format!("{codec}: {label}: {e}")),
        })
        .collect()
}

fn ipc<T: Serialize + DeserializeOwned>(v: &T) -> Result<T, String> {
    let bytes = vigil_ipc::encode(v).map_err(|e| format!("encode: {e}"))?;
    vigil_ipc::decode(&bytes).map_err(|e| format!("decode: {e}"))
}

fn tcp<T: Serialize + DeserializeOwned>(v: &T) -> Result<T, String> {
    let mut buf = Vec::new();
    vigil_nodes::wire::write_frame(&mut buf, v).map_err(|e| format!("write_frame: {e}"))?;
    vigil_nodes::wire::read_frame(&mut buf.as_slice()).map_err(|e| format!("read_frame: {e}"))
}

/// A node's request and reply as they cross vigil-ipc: the node envelope
/// around the request, and the node's Result around its reply (serve.rs).
fn node_failures<Req, Rep>() -> Vec<String>
where
    Req: Serialize + DeserializeOwned + PartialEq + Debug + Clone,
    Rep: Serialize + DeserializeOwned + PartialEq + Debug + Clone,
{
    let reqs = samples::<Req>();
    let reps = samples::<Rep>();
    let mut f = failures("vigil-ipc", &reqs, ipc);
    f.extend(failures("vigil-ipc", &reps, ipc));
    let wrapped: Vec<(String, Envelope<Req>)> = reqs.iter().map(|(l, v)| (format!("Envelope::Work({l})"), Envelope::Work(v.clone()))).collect();
    f.extend(failures("vigil-ipc", &wrapped, ipc));
    let replies: Vec<(String, Result<EnvelopeRep<Rep>, BadRequest>)> =
        reps.iter().map(|(l, v)| (format!("Ok(EnvelopeRep::Work({l}))"), Ok(EnvelopeRep::Work { rep: v.clone(), node_ns: 7 }))).collect();
    f.extend(failures("vigil-ipc", &replies, ipc));
    f
}

#[test]
fn every_node_message_survives_the_bus_encoding() {
    let mut f = node_failures::<CeilingReq, CeilingRep>();
    f.extend(node_failures::<CareReq, CareRep>());
    f.extend(node_failures::<RobotReq, RobotRep>());
    assert!(f.is_empty(), "{} message(s) do not survive the bus:\n{}", f.len(), f.join("\n"));
}

#[test]
fn every_host_envelope_survives_the_gateway_link() {
    let mut reqs = samples::<HostReq>();
    let mut reps = samples::<HostRep>();
    // The host's envelopes around every node message sample (the sampler puts a
    // nested enum at its first or last variant only).
    for (l, r) in samples::<CeilingReq>() {
        reqs.push((format!("HostReq::Ceiling({l})"), HostReq::Ceiling(r)));
    }
    for (l, r) in samples::<CareReq>() {
        reqs.push((format!("HostReq::Care({l})"), HostReq::Care(r)));
    }
    for (l, r) in samples::<RobotReq>() {
        reqs.push((format!("HostReq::Robot({l})"), HostReq::Robot(r)));
    }
    for (l, rep) in samples::<CeilingRep>() {
        reps.push((format!("HostRep::Ceiling({l})"), HostRep::Ceiling { rep, node_ns: 7, ipc_ns: 11 }));
    }
    for (l, rep) in samples::<CareRep>() {
        reps.push((format!("HostRep::Care({l})"), HostRep::Care { rep, node_ns: 7, ipc_ns: 11 }));
    }
    for (l, rep) in samples::<RobotRep>() {
        reps.push((format!("HostRep::Robot({l})"), HostRep::Robot { rep, node_ns: 7, ipc_ns: 11 }));
    }
    let mut f = failures("vigil-ipc", &reqs, ipc);
    f.extend(failures("vigil-ipc", &reps, ipc));
    f.extend(failures("tcp wire", &reqs, tcp));
    f.extend(failures("tcp wire", &reps, tcp));
    assert!(f.is_empty(), "{} envelope(s) do not survive the gateway link:\n{}", f.len(), f.join("\n"));
}

/// The sampler covers what it says: every variant, both nested-enum plans, and
/// each Option field None in turn (checked on a type whose shape is known).
#[test]
fn the_sampler_makes_every_variant_and_each_option_none_in_turn() {
    let (_, variants, options) = sample::<CeilingRep>(Plan { variant: 3, none_at: None, all_none: false, empty: false, nested_last: false });
    assert_eq!(variants.len(), 8, "{variants:?}");
    assert!(options > 0, "CeilingRep::Camera holds Option fields");
    let camera: Vec<CeilingRep> = samples::<CeilingRep>().into_iter().filter(|(l, _)| l.starts_with("CeilingRep::Camera ")).map(|(_, v)| v).collect();
    // Ok and Err (Result's first and last variant), and the walker's bound None while the walker is Some.
    assert!(camera.iter().any(|v| matches!(v, CeilingRep::Camera(Err(_)))));
    assert!(camera.iter().any(|v| matches!(v, CeilingRep::Camera(Ok(o)) if o.frame.walker.as_ref().is_some_and(|w| w.position.is_some() && w.position_error_m.is_none()))));
    assert!(camera.iter().any(|v| matches!(v, CeilingRep::Camera(Ok(o)) if o.frame.walker.as_ref().is_some_and(|w| w.position_error_m.is_some()))));
}

/// The `skip_serializing_if` predicates some sample makes true, so that the
/// round trips above meet every skip they allow: (predicate, which samples).
/// A predicate on a bool, a number or an enum's middle variant would skip on
/// values no sample holds, and pass them unseen.
const EXERCISED: [(&str, &str); 4] = [
    ("Option::is_none", "each Option field None in turn, then every Option None"),
    ("Vec::is_empty", "every sequence and map empty"),
    // True for the enum's first variant (vigil-contract frame.rs), which every
    // nested enum takes on the first-variant plan (checked below).
    ("LyingSide::is_supine", "nested enums at their first variant: Supine"),
    ("DuvetCover::is_auto", "nested enums at their first variant: Auto"),
];

/// The struct or enum a source line opens, by name (`pub`, `pub(crate)` or none).
fn item_name(line: &str) -> Option<&str> {
    let mut t = line.trim_start();
    if let Some(rest) = t.strip_prefix("pub(") {
        t = rest.split_once(')')?.1.trim_start();
    } else if let Some(rest) = t.strip_prefix("pub ") {
        t = rest.trim_start();
    }
    let rest = t.strip_prefix("struct ").or_else(|| t.strip_prefix("enum "))?;
    let name = rest.split(|c: char| !(c.is_alphanumeric() || c == '_')).next()?;
    (!name.is_empty()).then_some(name)
}

/// The predicate of a `skip_serializing_if = "…"` on a source line (not in a comment).
fn skip_predicate(line: &str) -> Option<&str> {
    if line.trim_start().starts_with("//") {
        return None;
    }
    let after = line.split_once("skip_serializing_if")?.1.trim_start().strip_prefix('=')?;
    after.trim_start().strip_prefix('"')?.split_once('"').map(|(p, _)| p)
}

/// Every `skip_serializing_if` in the workspace crates' sources, with the
/// struct or enum whose body holds it: (type, predicate, file:line).
fn skip_predicates() -> Vec<(String, String, String)> {
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())).flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for c in std::fs::read_dir(&crates).unwrap().flatten() {
        let src = c.path().join("src");
        if src.is_dir() {
            walk(&src, &mut files);
        }
    }
    files.sort();
    let mut found = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        let mut item = None;
        for (i, line) in text.lines().enumerate() {
            if let Some(name) = item_name(line) {
                item = Some(name.to_string());
            }
            if let (Some(p), Some(ty)) = (skip_predicate(line), &item) {
                let at = format!("{}:{}", f.strip_prefix(&crates).unwrap_or(&f).display(), i + 1);
                found.push((ty.clone(), p.to_string(), at));
            }
        }
    }
    found
}

/// Every `skip_serializing_if` on a type the bus messages reach is one the
/// sampler makes true, so the round trips above see what it skips.
#[test]
fn every_skip_predicate_on_a_bus_type_is_one_the_sampler_exercises() {
    // Every message the round trips sample, and the node envelopes around them.
    let _ = (samples::<CeilingReq>(), samples::<CeilingRep>(), samples::<CareReq>(), samples::<CareRep>());
    let _ = (samples::<RobotReq>(), samples::<RobotRep>(), samples::<HostReq>(), samples::<HostRep>());
    let _ = (samples::<Envelope<CeilingReq>>(), samples::<Result<EnvelopeRep<CeilingRep>, BadRequest>>());
    let reached = REACHED.with(|r| r.borrow().clone());
    // The walk reached the message types and the camera frame's object (805c008's field).
    for ty in ["CeilingReq", "HostRep", "PerceivedObject", "BadRequest"] {
        assert!(reached.contains(ty), "{ty} not reached: {reached:?}");
    }
    let all = skip_predicates();
    // The scan finds predicates and names their type: PersonFrame holds the two enum ones.
    for p in ["LyingSide::is_supine", "DuvetCover::is_auto"] {
        assert!(all.iter().any(|(ty, q, _)| ty == "PersonFrame" && q == p), "the scan did not find PersonFrame's {p}");
    }
    assert!(all.iter().filter(|(_, p, _)| p == "Option::is_none").count() > 10, "the scan found too few Option::is_none");
    let allowed: BTreeSet<&str> = EXERCISED.iter().map(|(p, _)| *p).collect();
    let on_bus: Vec<&(String, String, String)> = all.iter().filter(|(ty, _, _)| reached.contains(ty.as_str())).collect();
    let bad: Vec<String> = on_bus
        .iter()
        .filter(|(_, p, _)| !allowed.contains(p.as_str()))
        .map(|(ty, p, at)| format!("{at}: {ty}: skip_serializing_if = \"{p}\""))
        .collect();
    assert!(
        bad.is_empty(),
        "{} skip predicate(s) on bus types that no sample makes true (add a sample that does, then the predicate to EXERCISED, or drop the skip):\n{}",
        bad.len(),
        bad.join("\n")
    );
    // The enum predicates are true for the variant the sampler gives every nested enum.
    let first = Plan { variant: 0, none_at: None, all_none: false, empty: false, nested_last: false };
    assert_eq!(sample::<LyingSide>(first).0, LyingSide::Supine);
    assert_eq!(sample::<DuvetCover>(first).0, DuvetCover::Auto);
    println!("{} skip predicate(s) in the sources, {} on the {} types the bus messages reach", all.len(), on_bus.len(), reached.len());
    for (ty, p, at) in &on_bus {
        println!("  {at}: {ty}: {p}");
    }
}

/// The scanner's two parsers, on the forms the sources use.
#[test]
fn the_source_scan_reads_items_and_predicates() {
    assert_eq!(item_name("pub struct PersonFrame {"), Some("PersonFrame"));
    assert_eq!(item_name("pub(crate) enum Mode<T> {"), Some("Mode"));
    assert_eq!(item_name("    struct Inner(u32);"), Some("Inner"));
    assert_eq!(item_name("pub fn structure() {}"), None);
    assert_eq!(item_name("let s = struct_name;"), None);
    assert_eq!(skip_predicate(r#"    #[serde(default, skip_serializing_if = "LyingSide::is_supine")]"#), Some("LyingSide::is_supine"));
    assert_eq!(skip_predicate(r#"#[serde(skip_serializing_if="Vec::is_empty", default)]"#), Some("Vec::is_empty"));
    assert_eq!(skip_predicate(r#"    // not skip_serializing_if = "Option::is_none": postcard"#), None);
    assert_eq!(skip_predicate("    pub x: u32,"), None);
}

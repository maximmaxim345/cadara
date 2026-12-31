//! A log holding every kind of change the app writes decodes and replays to
//! its recorded state, and holds every variant of every enum it reaches.
//!
//! `data/every-change/log.jsonl` is a project log, one entry per line, as
//! the app writes it. Lines are only ever added, never changed, so the log
//! stays as older builds wrote it and a saved type that gains a field
//! without a default fails to read it. A new variant of an enum the log
//! reaches fails the test until a line uses it. An enum that only sits in
//! fields every line leaves empty goes unchecked.
//!
//! Every line read and written again keeps each field and value it has. It gains only the fields
//! `gained` names, which a type got after the line was written.
//!
//! With `CADARA_RECORD=1`
//! (`CADARA_RECORD=1 cargo nextest run -p cadara --test every_change`) the
//! test adds lines using the variants the log lacks, writes the replayed
//! state to `state.json` and fails, so a recording run never passes. A commit that changes the state recorded for
//! existing lines says in its message why it was wrong, since replaying a
//! saved change differently changes saved projects.
//!
//! Two branches that each added lines conflict in both files. To settle it, keep
//! the lines of both sides in `log.jsonl`, those of `main` first, delete the
//! conflict markers and record again. That run numbers the lines after those of
//! `main` on from its last one, as if they were written after it, and writes
//! `state.json` whole, so it does not matter which side of that one is kept.
//!
//! `state-v1.json` is the state recorded for the lines written before format version 2, which
//! a file of version 1 holding only them replays to on the path of version 1. It is never
//! recorded again.

mod common;

use assembly_module::AssemblyModule;
use drawing_module::DrawingModule;
use modeling_module::ModelingModule;
use serde::de::value::Error;
use serde::de::{
    DeserializeOwned, DeserializeSeed, EnumAccess, IntoDeserializer, MapAccess, SeqAccess,
    VariantAccess, Visitor,
};
use serde::{forward_to_deserialize_any, Deserializer, Serialize};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// Variants the app never writes, or leaves out as the default, which the log leaves out.
const NEVER_WRITTEN: &[(&str, &str)] = &[
    ("LogPayload", "Checkpoint"),
    ("SketchEntity", "Curve"),
    ("FileFormat", "Step"),
];

/// The part, the assembly and the drawing the log's own lines create, which added lines change.
const PART: &str = "da7a0000-0000-4000-8000-000000000001";
const ASSEMBLY: &str = "da7a0000-0000-4000-8000-000000000002";
const DRAWING: &str = "da7a0000-0000-4000-8000-000000000005";

fn path(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/every-change")
        .join(file)
}

fn read_log() -> Vec<String> {
    std::fs::read_to_string(path("log.jsonl"))
        .expect("the log is readable")
        .lines()
        .map(str::to_owned)
        .collect()
}

fn parsed(log: &[String]) -> Vec<Value> {
    log.iter()
        .enumerate()
        .map(|(n, line)| {
            serde_json::from_str(line).unwrap_or_else(|e| panic!("line {}: {e}", n + 1))
        })
        .collect()
}

fn modeling() -> String {
    <ModelingModule as module::Module>::uuid().to_string()
}

fn assembly() -> String {
    <AssemblyModule as module::Module>::uuid().to_string()
}

fn drawing() -> String {
    <DrawingModule as module::Module>::uuid().to_string()
}

fn branches() -> String {
    <project::BranchesModule as module::Module>::uuid().to_string()
}

fn materials() -> String {
    <materials::MaterialsModule as module::Module>::uuid().to_string()
}

fn render_setup() -> String {
    <render_setup::RenderSetupModule as module::Module>::uuid().to_string()
}

fn annotations() -> String {
    <annotations::AnnotationsModule as module::Module>::uuid().to_string()
}

fn info() -> String {
    <project_info::ProjectInfoModule as module::Module>::uuid().to_string()
}

/// The session of the lines a recording adds, which the log declares.
const SESSION: &str = "5e55107e-0000-4000-8000-000000000002";

/// The log as a saved project, every module at the version 1 it had when the log was written.
fn saved(log: &[String]) -> Vec<u8> {
    let head = json!({
        "modules": {
            modeling(): 1,
            assembly(): 1,
            branches(): 1,
            drawing(): 1,
            info(): 1,
            materials(): 1,
            render_setup(): 1,
            annotations(): 1,
        },
        "uuid": "7e57da7a-0000-4000-8000-000000000001",
    })
    .to_string();
    let body = format!(
        "{},\"log\":[{}]}}",
        head.trim_end_matches('}'),
        log.join(",")
    );
    project::format::encode(body.as_bytes())
}

/// The lines written before format version 2, as a file of version 1 saved them: prefix
/// version 1 and the open branch in the body.
fn saved_version_1(log: &[String]) -> Vec<u8> {
    let head = json!({
        "modules": { modeling(): 1, assembly(): 1 },
        "uuid": "7e57da7a-0000-4000-8000-000000000001",
        "branch": "00000000-0000-0000-0000-000000000000",
        "lamport_clock": log.len(),
    })
    .to_string();
    let body = format!(
        "{},\"log\":[{}]}}",
        head.trim_end_matches('}'),
        log.join(",")
    );
    let mut out = b"CADARA".to_vec();
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend(project::format::deflate(body.as_bytes()));
    out
}

fn state(view: &project::ProjectView) -> Value {
    let mut documents: Vec<_> = view.documents().collect();
    documents.sort_by_key(|d| d.id);
    let data = |id: project::DataId| {
        if let Some(part) = view.open_data_by_id::<ModelingModule>(id) {
            json!({ "id": id, "part": part.persistent, "user": part.persistent_user })
        } else if let Some(assembly) = view.open_data_by_id::<AssemblyModule>(id) {
            json!({ "id": id, "assembly": assembly.persistent, "user": assembly.persistent_user })
        } else if let Some(drawing) = view.open_data_by_id::<DrawingModule>(id) {
            json!({ "id": id, "drawing": drawing.persistent })
        } else if let Some(list) = view.open_data_by_id::<project::BranchesModule>(id) {
            json!({ "id": id, "branches": list.persistent, "user": list.persistent_user })
        } else if let Some(library) = view.open_data_by_id::<materials::MaterialsModule>(id) {
            json!({ "id": id, "materials": library.persistent, "user": library.persistent_user })
        } else if let Some(setup) = view.open_data_by_id::<render_setup::RenderSetupModule>(id) {
            json!({ "id": id, "render_setup": setup.persistent })
        } else if let Some(comments) = view.open_data_by_id::<annotations::AnnotationsModule>(id) {
            json!({ "id": id, "annotations": comments.persistent })
        } else if let Some(info) = view.open_data_by_id::<project_info::ProjectInfoModule>(id) {
            json!({ "id": id, "info": info.persistent })
        } else {
            panic!("data {id:?} is of no known module")
        }
    };
    let mut outside: Vec<project::DataId> = view
        .data_ids()
        .filter(|id| view.owner_of(*id).is_none())
        .collect();
    outside.sort();
    json!({
        "folders": view.folders(),
        "outside": outside.iter().map(|id| data(*id)).collect::<Vec<_>>(),
        "documents": documents.iter().map(|d| json!({
            "id": d.id,
            "path": d.path(),
            "primary": d.primary(),
            "data": d.data().iter().map(|id| data(*id)).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

/// Per enum reached, by its name and variants, the variants seen.
#[derive(Default, Clone)]
struct Seen(RefCell<BTreeMap<Enum, BTreeSet<String>>>);

/// An enum by its name and its variants.
type Enum = (&'static str, &'static [&'static str]);

impl Seen {
    fn trace<T: DeserializeOwned>(&self, value: &Value) -> Result<T, Error> {
        T::deserialize(Tracer { value, seen: self })
    }

    fn record(&self, name: &'static str, variants: &'static [&'static str], variant: &str) {
        self.0
            .borrow_mut()
            .entry((name, variants))
            .or_default()
            .insert(variant.to_owned());
    }

    /// The variants of an enum not seen yet, by index.
    fn lacking(&self, name: &'static str, variants: &'static [&'static str]) -> Vec<usize> {
        let seen = self.0.borrow();
        let used = seen.get(&(name, variants));
        (0..variants.len())
            .filter(|i| {
                !used.is_some_and(|u| u.contains(variants[*i]))
                    && !NEVER_WRITTEN.contains(&(name, variants[*i]))
            })
            .collect()
    }

    fn missing(&self) -> Vec<String> {
        self.0
            .borrow()
            .keys()
            .filter_map(|&(name, variants)| {
                let left: Vec<&str> = self
                    .lacking(name, variants)
                    .into_iter()
                    .map(|i| variants[i])
                    .collect();
                (!left.is_empty()).then(|| format!("{name}: {}", left.join(", ")))
            })
            .collect()
    }

    fn count(&self) -> usize {
        self.0.borrow().values().map(BTreeSet::len).sum()
    }
}

/// Deserializes a JSON value as `serde_json` does, recording every enum variant it passes.
#[derive(Clone, Copy)]
struct Tracer<'a> {
    value: &'a Value,
    seen: &'a Seen,
}

impl<'de> Deserializer<'de> for Tracer<'_> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.value {
            Value::Null => visitor.visit_unit(),
            Value::Bool(b) => visitor.visit_bool(*b),
            Value::Number(n) => match (n.as_u64(), n.as_i64(), n.as_f64()) {
                (Some(u), _, _) => visitor.visit_u64(u),
                (_, Some(i), _) => visitor.visit_i64(i),
                (_, _, Some(f)) => visitor.visit_f64(f),
                _ => Err(serde::de::Error::custom("unreadable number")),
            },
            Value::String(s) => visitor.visit_str(s),
            Value::Array(items) => visitor.visit_seq(Items {
                items: items.iter(),
                seen: self.seen,
            }),
            Value::Object(map) => visitor.visit_map(Entries {
                entries: map.iter(),
                value: None,
                seen: self.seen,
            }),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.value {
            Value::Null => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        let (variant, content) = match self.value {
            Value::String(variant) => (variant, None),
            Value::Object(map) if map.len() == 1 => {
                let (variant, content) = map.iter().next().expect("the map has one entry");
                (variant, Some(content))
            }
            _ => return Err(serde::de::Error::custom(format!("{name} is not an enum"))),
        };
        self.seen.record(name, variants, variant);
        visitor.visit_enum(Variant {
            variant,
            content,
            seen: self.seen,
        })
    }

    /// The key of a map is text, also for a number.
    fn deserialize_u32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.value.as_str().and_then(|key| key.parse().ok()) {
            Some(number) => visitor.visit_u32(number),
            None => self.deserialize_any(visitor),
        }
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u64 u128 f32 f64 char str string
        bytes byte_buf unit unit_struct seq tuple tuple_struct map struct
        identifier ignored_any
    }
}

struct Items<'a> {
    items: std::slice::Iter<'a, Value>,
    seen: &'a Seen,
}

impl<'de> SeqAccess<'de> for Items<'_> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Error> {
        self.items
            .next()
            .map(|value| {
                seed.deserialize(Tracer {
                    value,
                    seen: self.seen,
                })
            })
            .transpose()
    }
}

struct Entries<'a> {
    entries: serde_json::map::Iter<'a>,
    value: Option<&'a Value>,
    seen: &'a Seen,
}

impl<'de> MapAccess<'de> for Entries<'_> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Error> {
        let Some((key, value)) = self.entries.next() else {
            return Ok(None);
        };
        self.value = Some(value);
        seed.deserialize(Tracer {
            value: &Value::String(key.clone()),
            seen: self.seen,
        })
        .map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        seed.deserialize(Tracer {
            value: self.value.take().expect("a key comes before its value"),
            seen: self.seen,
        })
    }
}

struct Variant<'a> {
    variant: &'a str,
    content: Option<&'a Value>,
    seen: &'a Seen,
}

impl<'de, 'a> EnumAccess<'de> for Variant<'a> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), Error> {
        let variant = seed.deserialize(self.variant.into_deserializer())?;
        Ok((variant, self))
    }
}

impl<'de> VariantAccess<'de> for Variant<'_> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        match self.content {
            None | Some(Value::Null) => Ok(()),
            Some(_) => Err(serde::de::Error::custom("a unit variant holds a value")),
        }
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(self.inner()?)
    }

    fn tuple_variant<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value, Error> {
        self.inner()?.deserialize_any(visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.inner()?.deserialize_any(visitor)
    }
}

impl<'a> Variant<'a> {
    fn inner(&self) -> Result<Tracer<'a>, Error> {
        let value = self
            .content
            .ok_or_else(|| serde::de::Error::custom("the variant holds no value"))?;
        Ok(Tracer {
            value,
            seen: self.seen,
        })
    }
}

/// Traces one log entry: its payload and each change, the transactions as their module's arguments.
fn trace_entry(seen: &Seen, entry: &Value) -> Result<(), String> {
    let mut outer = entry.clone();
    let mut changes = Value::Null;
    for key in ["Changes", "UserState"] {
        if let Some(list) = outer["payload"].get_mut(key) {
            changes = std::mem::replace(list, json!([]));
        }
    }
    let changes = changes.as_array().cloned().unwrap_or_default();
    seen.trace::<project::LogEntry>(&outer)
        .map_err(|e| format!("entry: {e}"))?;
    for change in &changes {
        let (kind, args) = match change.as_object().and_then(|c| c.iter().next()) {
            Some((kind, inner)) if kind == "Transaction" || kind == "UserTransaction" => {
                (kind.as_str(), &inner["args"])
            }
            // A choice traces as a change without its args, which then trace as a transaction.
            Some((kind, inner)) if kind == "Resolve" => {
                let mut bare = change.clone();
                bare["Resolve"]
                    .as_object_mut()
                    .expect("a choice is an object")
                    .remove("args");
                seen.trace::<project::Change>(&bare)
                    .map_err(|e| format!("change: {e}"))?;
                if inner["args"].is_null() {
                    continue;
                }
                ("Transaction", &inner["args"])
            }
            _ => {
                seen.trace::<project::Change>(change)
                    .map_err(|e| format!("change: {e}"))?;
                continue;
            }
        };
        // Records the variant, the arguments need the registry the tracer has no access to.
        let _ = seen.trace::<project::Change>(change);
        let module = args["module"].as_str().unwrap_or_default();
        let data = &args["data"];
        let traced = match (kind, module) {
            ("Transaction", m) if m == modeling() => seen
                .trace::<modeling_module::persistent_data::ModelingTransaction>(data)
                .map(drop),
            ("Transaction", m) if m == assembly() => seen
                .trace::<assembly_module::assembly::AssemblyTransaction>(data)
                .map(drop),
            ("Transaction", m) if m == drawing() => seen
                .trace::<drawing_module::DrawingTransaction>(data)
                .map(drop),
            ("UserTransaction", m) if m == modeling() => seen
                .trace::<modeling_module::persistent_user_data::UserChange>(data)
                .map(drop),
            ("UserTransaction", m) if m == assembly() => seen
                .trace::<assembly_module::user_data::UserChange>(data)
                .map(drop),
            ("Transaction", m) if m == branches() => {
                seen.trace::<project::BranchListArgs>(data).map(drop)
            }
            ("UserTransaction", m) if m == branches() => {
                seen.trace::<project::OpenBranchArgs>(data).map(drop)
            }
            ("Transaction", m) if m == materials() => {
                seen.trace::<materials::LibraryChange>(data).map(drop)
            }
            ("Transaction", m) if m == render_setup() => seen
                .trace::<render_setup::RenderSetupChange>(data)
                .map(drop),
            ("Transaction", m) if m == annotations() => {
                seen.trace::<annotations::AnnotationsChange>(data).map(drop)
            }
            ("Transaction", m) if m == info() => {
                seen.trace::<project_info::InfoChange>(data).map(drop)
            }
            _ => return Err(format!("{kind} of unknown module {module}")),
        };
        traced.map_err(|e| format!("{kind}: {e}"))?;
    }
    Ok(())
}

macro_rules! small_numbers {
    ($($method:ident)*) => {
        $(fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            self.deserialize_u64(visitor)
        })*
    };
}

/// Makes values of saved types, choosing the variants `Seen` lacks where it can and others at random.
#[derive(Clone, Copy)]
struct Sampler<'a> {
    seen: &'a Seen,
    random: &'a Cell<u64>,
    depth: usize,
}

impl<'a> Sampler<'a> {
    fn pick(self, n: usize) -> usize {
        let mut x = self.random.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.random.set(x);
        usize::try_from(x % n as u64).expect("below n")
    }

    const fn deeper(self) -> Self {
        Self {
            depth: self.depth + 1,
            ..self
        }
    }

    /// Whether lists, maps and options still get an element, so recursive types end.
    const fn room(self) -> bool {
        self.depth < 8
    }

    const fn items(self, left: usize) -> Samples<'a> {
        Samples {
            sampler: self,
            left,
        }
    }
}

struct Samples<'a> {
    sampler: Sampler<'a>,
    left: usize,
}

impl<'de> SeqAccess<'de> for Samples<'_> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Error> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        seed.deserialize(self.sampler.deeper()).map(Some)
    }
}

impl<'de> MapAccess<'de> for Samples<'_> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Error> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        seed.deserialize(self.sampler.deeper()).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        seed.deserialize(self.sampler.deeper())
    }
}

impl<'de> Deserializer<'de> for Sampler<'_> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_bool(self.pick(2) == 1)
    }

    fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_u64(1 + self.pick(3) as u64)
    }

    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_f64(0.5 + self.pick(40) as f64 / 4.0)
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let id = (0..2).fold(0_u128, |id, _| (id << 64) | self.pick(usize::MAX) as u128);
        visitor.visit_string(uuid::Uuid::from_u128(id).to_string())
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let hex: String = (0..64)
            .map(|_| char::from_digit(self.pick(16) as u32, 16).expect("a hex digit"))
            .collect();
        visitor.visit_string(hex)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        if self.room() && self.pick(4) != 0 {
            visitor.visit_some(self.deeper())
        } else {
            visitor.visit_none()
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(self.items(usize::from(self.room())))
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(self.items(len))
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_map(self.items(usize::from(self.room())))
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_seq(self.items(fields.len()))
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        if self.depth > 40 {
            return Err(serde::de::Error::custom(format!("{name} nests too deep")));
        }
        let lacking = self.seen.lacking(name, variants);
        let index = if self.room() && !lacking.is_empty() {
            lacking[self.pick(lacking.len())]
        } else {
            self.pick(variants.len())
        };
        self.seen.record(name, variants, variants[index]);
        visitor.visit_enum(SampledVariant {
            variant: variants[index],
            sampler: self.deeper(),
        })
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_seq(self.items(len))
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_char('a')
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_bytes(&[])
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_bytes(&[])
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_f64(visitor)
    }

    small_numbers! {
        deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64 deserialize_i128
        deserialize_u8 deserialize_u16 deserialize_u32 deserialize_u128
    }

    forward_to_deserialize_any! { identifier ignored_any }
}

struct SampledVariant<'a> {
    variant: &'static str,
    sampler: Sampler<'a>,
}

impl<'de, 'a> EnumAccess<'de> for SampledVariant<'a> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), Error> {
        let variant = seed.deserialize(self.variant.into_deserializer())?;
        Ok((variant, self))
    }
}

impl<'de> VariantAccess<'de> for SampledVariant<'_> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        Ok(())
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(self.sampler)
    }

    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(self.sampler.items(len))
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_seq(self.sampler.items(fields.len()))
    }
}

/// The data a transaction changes and whether it is per-user state.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Part,
    PartUser,
    Assembly,
    AssemblyUser,
    Drawing,
}

/// A sampled value with what `seen` holds once it counts the variants the value keeps when read back.
fn sample<T: DeserializeOwned + Serialize>(
    seen: &Seen,
    random: &Cell<u64>,
) -> Result<(Value, Seen), Error> {
    let trial = seen.clone();
    let value = T::deserialize(Sampler {
        seen: &trial,
        random,
        depth: 0,
    })?;
    let value = serde_json::to_value(&value).map_err(serde::de::Error::custom)?;
    let kept = seen.clone();
    kept.trace::<T>(&value)?;
    Ok((value, kept))
}

/// Transaction arguments using the variants `seen` lacks, adding them to `seen`.
///
/// What it draws follows from `lamport`, the last one of the log, and from the variants `seen`
/// lacks, so neither a later recording nor one of another branch draws the same ids.
fn samples(seen: &mut Seen, lamport: u64) -> Vec<(Target, Value)> {
    let missing = seen.missing().join("\n");
    let drawn = missing.bytes().fold(lamport, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    let random = Cell::new(0x2545_f491_4f6c_dd1d ^ drawn);
    let mut found = Vec::new();
    let mut fruitless = 0;
    while fruitless < 20_000 {
        for target in [
            Target::Part,
            Target::PartUser,
            Target::Assembly,
            Target::AssemblyUser,
            Target::Drawing,
        ] {
            let value = match target {
                Target::Part => {
                    sample::<modeling_module::persistent_data::ModelingTransaction>(seen, &random)
                }
                Target::PartUser => {
                    sample::<modeling_module::persistent_user_data::UserChange>(seen, &random)
                }
                Target::Assembly => {
                    sample::<assembly_module::assembly::AssemblyTransaction>(seen, &random)
                }
                Target::AssemblyUser => {
                    sample::<assembly_module::user_data::UserChange>(seen, &random)
                }
                Target::Drawing => sample::<drawing_module::DrawingTransaction>(seen, &random),
            };
            if let Ok((value, kept)) = value {
                if kept.count() > seen.count() {
                    found.push((target, value));
                    *seen = kept;
                    fruitless = 0;
                    continue;
                }
            }
            fruitless += 1;
        }
    }
    found
}

/// The name of an externally tagged variant.
fn kind(value: &Value) -> &str {
    value
        .as_object()
        .and_then(|o| o.keys().next())
        .map_or_else(|| value.as_str().unwrap_or_default(), String::as_str)
}

/// The transactions of a log entry with what they change.
fn transactions(entry: &Value) -> Vec<(Target, Value)> {
    let payload = &entry["payload"];
    let changes = payload["Changes"]
        .as_array()
        .or_else(|| payload["UserState"].as_array());
    changes
        .into_iter()
        .flatten()
        .filter_map(|change| {
            let user = change.get("UserTransaction").is_some();
            let args = &change[kind(change)]["args"];
            let module = args["module"].as_str().unwrap_or_default();
            let target = match (module == modeling(), user) {
                _ if module == drawing() => Target::Drawing,
                (true, false) => Target::Part,
                (true, true) => Target::PartUser,
                (false, false) => Target::Assembly,
                (false, true) => Target::AssemblyUser,
            };
            args.get("data").map(|data| (target, data.clone()))
        })
        .collect()
}

/// Points the ids the sampled transactions name at what the log creates, so replaying them changes something.
fn aim(log: &[Value], found: &mut [(Target, Value)]) {
    let all: Vec<(Target, Value)> = log
        .iter()
        .flat_map(transactions)
        .chain(found.iter().cloned())
        .collect();
    let named = |target: Target, variant: &str, field: Option<&str>| -> Vec<Value> {
        all.iter()
            .filter(|(t, v)| *t == target && kind(v) == variant)
            .map(|(_, v)| field.map_or(&v[variant], |f| &v[variant][f]).clone())
            .collect()
    };
    let steps: Vec<(String, Value)> = all
        .iter()
        .filter(|(t, v)| *t == Target::Part && kind(v) == "Create")
        .map(|(_, v)| {
            (
                kind(&v["Create"]["operation"]).to_owned(),
                v["Create"]["id"].clone(),
            )
        })
        .collect();
    let (Some((_, first)), Some((_, last))) = (steps.first(), steps.last()) else {
        return;
    };
    let step_of = |operation: &str| {
        steps
            .iter()
            .find(|(k, _)| k == operation)
            .map_or_else(|| first.clone(), |(_, id)| id.clone())
    };
    let parameter = named(Target::Part, "SetParameter", Some("name"))
        .first()
        .cloned();
    let renamed = named(Target::Part, "RenameParameter", Some("to"))
        .first()
        .cloned();
    let instance = named(Target::Assembly, "AddInstance", Some("id"))
        .first()
        .cloned();
    let joint = named(Target::Assembly, "AddJoint", Some("id"))
        .first()
        .cloned();
    let explosion = named(Target::Assembly, "AddExplosion", Some("id"))
        .first()
        .cloned();
    let link = named(Target::Assembly, "AddMotionLink", Some("id"))
        .first()
        .cloned();
    let inline = named(Target::Assembly, "AddInlinePart", Some("data"))
        .first()
        .cloned();
    let sheet = named(Target::Drawing, "AddSheet", Some("id"))
        .first()
        .cloned();
    let shown = named(Target::Drawing, "AddView", Some("view"))
        .first()
        .map(|view| view["id"].clone());
    let dimension = named(Target::Drawing, "AddDimension", Some("id"))
        .first()
        .cloned();
    let note = named(Target::Drawing, "AddNote", Some("note"))
        .first()
        .map(|note| note["id"].clone());
    let list = named(Target::Drawing, "AddPartsTable", Some("id"))
        .first()
        .cloned();
    for (target, value) in found.iter_mut() {
        let variant = kind(value).to_owned();
        let inner = &mut value[&variant];
        let set = |slot: &mut Value, to: Option<&Value>| {
            if let Some(to) = to {
                *slot = to.clone();
            }
        };
        match (*target, variant.as_str()) {
            (Target::Part, "Create") => inner["before"] = Value::Null,
            (Target::Part, "Edit") => {
                let operation = match kind(&inner["change"]) {
                    "ToChamfer" => "Fillet",
                    "ToFillet" => "Chamfer",
                    k => k,
                };
                inner["step_id"] = step_of(operation);
            }
            (Target::Part, "SetExpression" | "ReplaceReferences" | "Suppress" | "MarkPieces") => {
                inner["step_id"] = first.clone();
            }
            (Target::Part, "Rename") => inner["id"] = first.clone(),
            (Target::Part, "Reorder") => {
                inner["id"] = last.clone();
                inner["before"] = first.clone();
            }
            (Target::Part, "Delete") => inner["id"] = last.clone(),
            (Target::Part, "RenameParameter") => set(&mut inner["from"], parameter.as_ref()),
            (Target::Part, "DeleteParameter") => {
                set(&mut inner["name"], renamed.as_ref().or(parameter.as_ref()));
            }
            (Target::PartUser, "SetStepVisibility") => inner[0] = first.clone(),
            (Target::Assembly, "AddInstance") => inner["source"] = json!(PART),
            (Target::Assembly, "EditInstance") => set(&mut inner["id"], instance.as_ref()),
            (Target::Assembly, "RemoveInstance") => set(inner, instance.as_ref()),
            (Target::Assembly, "EditJoint") => set(&mut inner["id"], joint.as_ref()),
            (Target::Assembly, "RemoveJoint") => set(inner, joint.as_ref()),
            (Target::Assembly, "EditExplosion") => set(&mut inner["id"], explosion.as_ref()),
            (Target::Assembly, "RemoveExplosion") => set(inner, explosion.as_ref()),
            (Target::Assembly, "EditMotionLink") => set(&mut inner["id"], link.as_ref()),
            (Target::Assembly, "RemoveMotionLink") => set(inner, link.as_ref()),
            (Target::Assembly, "RenameInlinePart") => set(&mut inner["data"], inline.as_ref()),
            (Target::Assembly, "RemoveInlinePart") => set(inner, inline.as_ref()),
            (Target::Drawing, "AddView") => set(&mut inner["sheet"], sheet.as_ref()),
            (Target::Drawing, "EditSheet") => set(&mut inner["id"], sheet.as_ref()),
            (Target::Drawing, "EditView") => set(&mut inner["id"], shown.as_ref()),
            (Target::Drawing, "AddDimension") => set(&mut inner["view"], shown.as_ref()),
            (Target::Drawing, "EditDimension") => set(&mut inner["id"], dimension.as_ref()),
            (Target::Drawing, "AddNote") => set(&mut inner["sheet"], sheet.as_ref()),
            (Target::Drawing, "EditNote") => set(&mut inner["id"], note.as_ref()),
            (Target::Drawing, "AddPartsTable") => set(&mut inner["view"], shown.as_ref()),
            (Target::Drawing, "EditPartsTable") => set(&mut inner["id"], list.as_ref()),
            _ => {}
        }
    }
}

/// What a log entry holds before its payload, in the order the app writes it.
#[derive(Serialize)]
struct Head<'a> {
    lamport: u64,
    session: &'a str,
    wall_clock: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<&'a str>,
    seen: BTreeSet<Stamp>,
}

/// The clock and the session that name a log entry.
type Stamp = (u64, String);

#[derive(Serialize)]
struct Transaction<'a> {
    id: &'a str,
    args: Args,
}

/// Type-erased transaction arguments, which read `module` before `data`.
#[derive(Serialize)]
struct Args {
    module: String,
    data: Value,
}

fn lamport(entry: &Value) -> u64 {
    entry["lamport"].as_u64().expect("entries have a lamport")
}

fn stamp(entry: &Value) -> Stamp {
    let session = entry["session"].as_str().expect("entries have a session");
    (lamport(entry), session.to_owned())
}

/// The entry `session` writes after `log`, all of which it has seen.
fn entry_after(log: &[Value], session: &str, scope: Option<&str>, payload: &str) -> String {
    let last = log.last().expect("the log has its own lines");
    let own = log.iter().rev().find(|e| e["session"] == session);
    let wall_clock = last["wall_clock"]
        .as_u64()
        .expect("entries have a wall clock");
    let head = Head {
        lamport: lamport(last) + 1,
        session,
        wall_clock: wall_clock + 1000,
        scope,
        seen: [last].into_iter().chain(own).map(stamp).collect(),
    };
    let head = serde_json::to_string(&head).expect("a line serializes");
    let head = head.strip_suffix('}').expect("a head is an object");
    format!("{head},\"payload\":{payload}}}")
}

/// `log` with every line from the first one that does not follow the line above it written as if
/// it did: numbered on from there, having seen all lines above, in the current format.
fn renumbered(log: &[String]) -> Vec<String> {
    let mut entries = parsed(log);
    let follows = |above: &Value, entry: &Value| {
        lamport(entry) == lamport(above) + 1
            && (entry.get("seen").is_some() || above.get("seen").is_none())
    };
    let kept = entries
        .windows(2)
        .position(|pair| !follows(&pair[0], &pair[1]))
        .map_or(log.len(), |n| n + 1);
    let moved = entries.split_off(kept);
    let mut out = log[..kept].to_vec();
    let mut stamps = Vec::new();
    for (line, entry) in log[kept..].iter().zip(moved) {
        let session = entry
            .get("seen")
            .and_then(|_| entry["session"].as_str())
            .unwrap_or(SESSION);
        let (_, payload) = line
            .split_once(",\"payload\":")
            .expect("entries have a payload");
        let payload = payload.strip_suffix('}').expect("an entry is an object");
        let line = entry_after(
            &entries,
            session,
            entry["scope"].as_str(),
            &restamped(payload, &stamps),
        );
        let now: Value = serde_json::from_str(&line).expect("a line is JSON");
        let text = |entry| serde_json::to_string(&stamp(entry)).expect("a stamp serializes");
        stamps.push((text(&entry), text(&now)));
        entries.push(now);
        out.push(line);
    }
    out
}

/// `payload` naming the lines in `stamps` by their new stamp instead of their old one.
fn restamped(payload: &str, stamps: &[(String, String)]) -> String {
    let mut out = String::new();
    let mut rest = payload;
    while let Some(at) = rest.find('[') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let (old, new) = stamps
            .iter()
            .find(|(old, _)| rest.starts_with(old))
            .map_or(("[", "["), |(old, new)| (old, new));
        out.push_str(new);
        rest = &rest[old.len()..];
    }
    out + rest
}

/// `found` as log entries after `log`, removals last so the others still find what they change.
fn lines(log: &[Value], mut found: Vec<(Target, Value)>) -> Vec<String> {
    aim(log, &mut found);
    found.sort_by_key(|(_, v)| {
        matches!(
            kind(v),
            "Delete"
                | "DeleteParameter"
                | "RemoveInstance"
                | "RemoveJoint"
                | "RemoveMotionLink"
                | "RemoveInlinePart"
                | "RemoveExplosion"
        )
    });
    let mut log = log.to_vec();
    found
        .into_iter()
        .map(|(target, args)| {
            let (data, module) = match target {
                Target::Part | Target::PartUser => (PART, modeling()),
                Target::Assembly | Target::AssemblyUser => (ASSEMBLY, assembly()),
                Target::Drawing => (DRAWING, drawing()),
            };
            let user = matches!(target, Target::PartUser | Target::AssemblyUser);
            let (payload, change) = if user {
                ("UserState", "UserTransaction")
            } else {
                ("Changes", "Transaction")
            };
            let transaction = Transaction {
                id: data,
                args: Args { module, data: args },
            };
            let payload = BTreeMap::from([(payload, [BTreeMap::from([(change, transaction)])])]);
            let payload = serde_json::to_string(&payload).expect("a payload serializes");
            let line = entry_after(&log, SESSION, (!user).then_some(data), &payload);
            log.push(serde_json::from_str(&line).expect("a line is JSON"));
            line
        })
        .collect()
}

fn traced(log: &[Value]) -> Seen {
    let seen = Seen::default();
    for (n, entry) in log.iter().enumerate() {
        trace_entry(&seen, entry).unwrap_or_else(|e| panic!("line {}: {e}", n + 1));
    }
    seen
}

#[test]
fn the_log_holds_every_variant_and_replays_as_recorded() {
    let record = common::recording();
    let mut log = read_log();
    if record {
        log = renumbered(&log);
        let entries = parsed(&log);
        let mut seen = traced(&entries);
        let last = lamport(entries.last().expect("the log has its own lines"));
        log.extend(lines(&entries, samples(&mut seen, last)));
        let text: String = log.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(path("log.jsonl"), text).expect("the log is writable");
    }
    assert!(
        renumbered(&log) == log,
        "every-change/log.jsonl has a line that does not follow the one above it, CADARA_RECORD=1 numbers it on"
    );
    let missing = traced(&parsed(&log)).missing();
    assert!(
        missing.is_empty(),
        "every-change/log.jsonl lacks these variants, CADARA_RECORD=1 adds lines using them:\n{}",
        missing.join("\n")
    );

    let reg = modules::registry();
    let project = project::Project::from_bytes(&saved(&log), &reg).expect("the log loads");
    assert!(
        project.load_reports().is_empty(),
        "{:?}",
        project.load_reports()
    );
    let view = project.create_view(&reg).expect("the log replays");
    let now = state(&view);
    let state_path = path("state.json");
    if record {
        let text = serde_json::to_string_pretty(&now).expect("the state serializes");
        std::fs::write(&state_path, text + "\n").expect("the state is writable");
        common::written("every-change/log.jsonl and state.json");
    }
    let recorded: Value = serde_json::from_slice(
        &std::fs::read(&state_path).expect("the state exists, CADARA_RECORD=1 writes it"),
    )
    .expect("the state is JSON");
    let mut out = Vec::new();
    common::differences("state", &recorded, &now, 0.0, &mut out);
    assert!(
        out.is_empty(),
        "{} differences:\n{}",
        out.len(),
        out.join("\n")
    );
}

/// The fields an old line gains when it is written again, by the type that holds them, with the
/// default they read as. Each came after the line and is always written.
fn gained() -> [(&'static str, &'static str, Value); 10] {
    let open = json!({ "min": null, "max": null });
    [
        ("Hole", "drill", Value::Null),
        ("Hole", "points", Value::Null),
        ("Hole", "references", json!([])),
        ("Joint", "limits", json!({ "offset": open, "angle": open })),
        ("Lid", "snap", json!(false)),
        ("Lid", "snap_size", json!(0.5)),
        ("Sketch", "fillets", json!([])),
        ("Sketch", "polygons", json!([])),
        ("Sweep", "chain", json!(true)),
        ("View", "centers", json!(false)),
    ]
}

/// The type of the value under `key`, which mostly is a variant named like the type it holds.
fn type_under(key: &str) -> &str {
    match key {
        "AddJoint" => "Joint",
        "view" | "views" => "View",
        key => key,
    }
}

/// What `now`, written from what was read of `line`, lost, changed or gained beyond [`gained`].
/// Both lie under `key`.
fn rewritten(at: &str, key: &str, line: &Value, now: &Value, out: &mut Vec<String>) {
    match (line, now) {
        (Value::Object(line), Value::Object(now)) => {
            for (field, value) in line {
                let at = format!("{at}.{field}");
                match now.get(field) {
                    Some(now) => rewritten(&at, field, value, now, out),
                    None => out.push(format!("{at}: lost {value}")),
                }
            }
            for (field, value) in now.iter().filter(|(field, _)| !line.contains_key(*field)) {
                let holder = type_under(key);
                if !gained().contains(&(holder, field, value.clone())) {
                    out.push(format!("{at}: {holder} gained `{field}` as {value}"));
                }
            }
        }
        (Value::Array(line), Value::Array(now)) if line.len() == now.len() => {
            for (n, (line, now)) in line.iter().zip(now).enumerate() {
                rewritten(&format!("{at}[{n}]"), key, line, now, out);
            }
        }
        (line, now) if line != now => out.push(format!("{at}: was {line}, now {now}")),
        _ => {}
    }
}

#[test]
fn every_line_is_written_again_as_it_was() {
    let log = read_log();
    let project =
        project::Project::from_bytes(&saved(&log), &modules::registry()).expect("the log loads");
    assert_eq!(project.log().len(), log.len());
    let mut out = Vec::new();
    for (n, (line, entry)) in parsed(&log).iter().zip(project.log()).enumerate() {
        let now = serde_json::to_value(entry).expect("an entry serializes");
        rewritten(&format!("line {}", n + 1), "", line, &now, &mut out);
    }
    assert!(
        out.is_empty(),
        "Reading and writing the log changes it. A field it gained is new and always written: \
         give it a serde default and add it to `gained` with its type and that default. A field \
         it lost or a value that changed loses what people saved.\n{}",
        out.join("\n")
    );
}

#[test]
fn the_lines_of_version_1_replay_on_its_path_as_recorded_before_version_2() {
    let log = read_log();
    let old: Vec<String> = log
        .iter()
        .zip(parsed(&log))
        .take_while(|(_, entry)| entry.get("seen").is_none())
        .map(|(line, _)| line.clone())
        .collect();
    assert_eq!(old.len(), 272, "the lines older builds wrote");
    let reg = modules::registry();
    let project =
        project::Project::from_bytes(&saved_version_1(&old), &reg).expect("the old lines load");
    assert!(
        project.load_reports().is_empty(),
        "{:?}",
        project.load_reports()
    );
    let mut now = state(&project.create_view(&reg).expect("the old lines replay"));
    let outside = now
        .as_object_mut()
        .expect("the state is an object")
        .remove("outside");
    assert_eq!(
        outside,
        Some(json!([])),
        "no data outside a document before version 2"
    );
    let recorded: Value = serde_json::from_slice(
        &std::fs::read(path("state-v1.json")).expect("the state of version 1 exists"),
    )
    .expect("the state is JSON");
    let mut out = Vec::new();
    common::differences("state", &recorded, &now, 0.0, &mut out);
    assert!(
        out.is_empty(),
        "{} differences:\n{}",
        out.len(),
        out.join("\n")
    );
}

#[test]
fn the_lines_of_a_second_branch_are_numbered_on_from_the_first() {
    const OLD: &str = "5e55107e-0000-4000-8000-000000000001";
    let version_1 = |lamport: u64, payload: &str| {
        format!(
            r#"{{"lamport":{lamport},"session":"{OLD}","wall_clock":{lamport}000,"scope":"{PART}","payload":{payload}}}"#
        )
    };
    let line = |lamport: u64, seen: &str, payload: &str| {
        format!(
            r#"{{"lamport":{lamport},"session":"{SESSION}","wall_clock":{lamport}000,"seen":[{seen}],"payload":{payload}}}"#
        )
    };
    let at = |lamport: u64| format!(r#"[{lamport},"{SESSION}"]"#);
    let main = [
        version_1(1, r#"{"Old":1}"#),
        line(2, &format!(r#"[1,"{OLD}"]"#), r#"{"Both":[1.50]}"#),
        line(3, &at(2), r#"{"Main":[]}"#),
    ];
    let branch = [
        line(3, &at(2), r#"{"Branch":{"z":[1.50],"a":[]}}"#),
        line(4, &at(3), &format!(r#"{{"taken":[{},{}]}}"#, at(2), at(3))),
        version_1(5, r#"{"Older":[]}"#),
    ];
    let mut both = main.to_vec();
    both.extend(branch);
    let now = renumbered(&both);
    assert_eq!(now[..3], main, "the lines of the first branch stay");
    assert_eq!(now[3], line(4, &at(3), r#"{"Branch":{"z":[1.50],"a":[]}}"#));
    assert_eq!(
        now[4],
        line(5, &at(4), &format!(r#"{{"taken":[{},{}]}}"#, at(2), at(4))),
        "a line the branch names keeps being named"
    );
    let head = line(6, &at(5), r#"{"Older":[]}"#);
    assert_eq!(
        now[5],
        head.replace(r#","seen""#, &format!(r#","scope":"{PART}","seen""#)),
        "a line of format version 1 becomes a current one"
    );
    assert_eq!(renumbered(&now), now, "numbered lines stay");
}

#[test]
fn the_part_hidden_inside_a_placed_assembly_is_left_out_of_what_the_log_shows() {
    let reg = modules::registry();
    let log = read_log();
    let hides = (log.iter())
        .position(|line| line.contains("SetHiddenInside"))
        .expect("a line hides a part");
    let outer = project::DataId::from_uuid(uuid::uuid!("da7a0000-0000-4000-8000-000000000007"));
    let path = [
        uuid::uuid!("0ccc0000-0000-4000-8000-000000000003"),
        uuid::uuid!("0ccc0000-0000-4000-8000-000000000002"),
    ];
    let shows = |lines: &[String]| {
        let mut project =
            project::Project::from_bytes(&saved(lines), &reg).expect("the lines load");
        let view = project.create_view(&reg).expect("the log replays");
        // The workspace hides what the user hid when it opens the assembly.
        let mut cb = project::ChangeBuilder::from(&view);
        let data = view.open_data_by_id::<AssemblyModule>(outer);
        let data = data.expect("the lines create the outer assembly");
        for path in data.persistent_user.hidden_inside.iter().cloned() {
            let hide = assembly_module::session::SessionChange::ToggleHiddenInside(path);
            data.apply_session(hide, &mut cb);
        }
        project.apply_changes(cb, &reg).expect("the parts hide");
        let view = std::sync::Arc::new(project.create_view(&reg).expect("the log replays"));
        let built = model_cache::ModelCache::new(modules::kinds())
            .shown(&view, outer)
            .and_then(|shown| shown.output::<assembly_module::build::BuiltAssembly>())
            .expect("the outer assembly builds");
        let leaves = built.model.leaves();
        let part = leaves.iter().find(|leaf| leaf.ids() == path);
        let shown = part.expect("the path leads to a part").shown;
        (shown, built.model.shape.solids().len())
    };
    assert_eq!(shows(&log[..hides]), (true, 2));
    assert_eq!(shows(&log[..=hides]), (false, 1));
}

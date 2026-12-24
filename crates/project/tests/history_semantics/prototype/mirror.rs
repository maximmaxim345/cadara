//! The real `Project` beside each prototype peer. Every entry a peer writes or receives also goes
//! to a real project, converted to the stored form, and every view, review and delivery the
//! tests read is checked against the real one. The prototype stays as the oracle.

use super::entry::{Entry, Key, Op, Payload, Value, FORKS, LOCAL, MAIN};
use super::log::{Data, Document, State};
use super::review::Item;
use module::{DataSection, Module};
use project::fixed::{
    fixed_id, BRANCHES_MODULE, BRANCH_LIST, MATERIALS_MODULE, MATERIAL_LIBRARY, RENDER_SETUP,
    RENDER_SETUP_MODULE,
};
use project::{
    BranchId, Change, DataId, DocumentId, FieldWrite, FieldWrites, LogEntry, LogKey, LogPayload,
    ModuleId, ModuleRegistry, Path, Project, ProjectView, RemapReferences, ReviewItem, SessionId,
    TakenHistory, TakesHistories, UserId, ViewReport, FORKS_SCOPE,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

/// A stored value of the test modules, as the prototype's [`Value`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TValue {
    Num(i64),
    Expr(String),
    Text(String),
    Ref(DataId),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FieldArgs {
    Set {
        field: String,
        value: TValue,
    },
    Add {
        field: String,
        amount: i64,
    },
    Record {
        field: String,
        text: String,
    },
    Unset {
        field: String,
    },
    Forget {
        field: String,
        text: String,
    },
    /// The fields of `source` on `branch` at the history `taken`, as the writer had them.
    Pin {
        fields: Option<BTreeMap<String, TValue>>,
        branch: BranchId,
        taken: Vec<LogKey>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fields {
    pub fields: BTreeMap<String, TValue>,
}

fn forget(fields: &mut BTreeMap<String, TValue>, field: &str, text: &str) {
    if let Some(TValue::Text(t)) = fields.get(field) {
        let kept: Vec<&str> = t.lines().filter(|l| l != &text).collect();
        if kept.is_empty() {
            fields.remove(field);
        } else {
            fields.insert(field.to_string(), TValue::Text(kept.join("\n")));
        }
    }
}

impl DataSection for Fields {
    type Args = FieldArgs;

    fn apply(&mut self, args: Self::Args) {
        match args {
            FieldArgs::Set { field, value } => {
                self.fields.insert(field, value);
            }
            FieldArgs::Add { field, amount } => {
                let now = match self.fields.get(&field) {
                    Some(TValue::Num(n)) => *n,
                    _ => 0,
                };
                self.fields.insert(field, TValue::Num(now + amount));
            }
            FieldArgs::Record { field, text } => {
                let now = match self.fields.get(&field) {
                    Some(TValue::Text(t)) => TValue::Text(format!("{t}\n{text}")),
                    _ => TValue::Text(text),
                };
                self.fields.insert(field, now);
            }
            FieldArgs::Unset { field } => {
                self.fields.remove(&field);
            }
            FieldArgs::Forget { field, text } => forget(&mut self.fields, &field, &text),
            FieldArgs::Pin { fields, .. } => {
                if let Some(fields) = fields {
                    self.fields = fields;
                }
            }
        }
    }

    fn undo_history_name(_args: &Self::Args) -> String {
        "Edit".into()
    }
}

macro_rules! fields_module {
    ($name:ident, $uuid:expr) => {
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        pub struct $name;

        impl Module for $name {
            type PersistentData = Fields;
            type PersistentUserData = Fields;
            type SessionData = Fields;
            type SharedData = Fields;

            fn name() -> String {
                stringify!($name).into()
            }

            fn uuid() -> Uuid {
                $uuid
            }

            fn version() -> u32 {
                1
            }
        }

        impl FieldWrites for $name {
            fn field_writes(args: &FieldArgs) -> Vec<FieldWrite> {
                match args {
                    FieldArgs::Set { field, value } => vec![FieldWrite {
                        target: json!(field),
                        value: serde_json::to_value(value).expect("serializes"),
                    }],
                    _ => Vec::new(),
                }
            }

            fn write_field(_: &Fields, target: &Json, value: &Json) -> Option<FieldArgs> {
                Some(FieldArgs::Set {
                    field: target.as_str()?.to_string(),
                    value: serde_json::from_value(value.clone()).ok()?,
                })
            }

            fn field_value(data: &Fields, target: &Json, _written: &Json) -> Option<Json> {
                let value = data.fields.get(target.as_str()?)?;
                Some(serde_json::to_value(value).expect("serializes"))
            }
        }

        impl TakesHistories for $name {
            fn histories(args: &FieldArgs) -> Vec<TakenHistory> {
                match args {
                    FieldArgs::Pin { branch, taken, .. } => vec![TakenHistory {
                        branch: *branch,
                        taken: taken.clone(),
                    }],
                    _ => Vec::new(),
                }
            }

            fn rename_keys(args: &mut FieldArgs, rename: &mut dyn FnMut(&mut Vec<LogKey>)) {
                if let FieldArgs::Pin { taken, .. } = args {
                    rename(taken);
                }
            }
        }

        impl RemapReferences for $name {
            fn remap(data: &mut Fields, map: &HashMap<DataId, DataId>) {
                for value in data.fields.values_mut() {
                    if let TValue::Ref(id) = value {
                        if let Some(new) = map.get(id) {
                            *id = *new;
                        }
                    }
                }
            }
        }
    };
}

fields_module!(
    Modeling,
    Uuid::from_u128(0x5e1d_1b2e_7a40_4c1b_9a5e_1f3c_2d4b_6a01)
);
fields_module!(Branches, BRANCHES_MODULE.uuid());
fields_module!(Materials, MATERIALS_MODULE.uuid());
fields_module!(Render, RENDER_SETUP_MODULE.uuid());

/// The registry of the mirrors: the four test modules, the branch list project wide.
pub fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    macro_rules! register {
        ($m:ty) => {
            reg.register::<$m>();
            reg.register_field_writes::<$m>();
            reg.register_taken::<$m>();
            reg.register_remap::<$m>();
        };
    }
    register!(Modeling);
    register!(Branches);
    register!(Materials);
    register!(Render);
    reg.register_project_wide::<Branches>();
    reg
}

fn module_id(module: &str) -> ModuleId {
    match module {
        "branches" => BRANCHES_MODULE,
        "materials" => MATERIALS_MODULE,
        "render" => RENDER_SETUP_MODULE,
        _ => ModuleId::from_module::<Modeling>(),
    }
}

fn module_name(module: ModuleId) -> String {
    match module {
        m if m == BRANCHES_MODULE => "branches",
        m if m == MATERIALS_MODULE => "materials",
        m if m == RENDER_SETUP_MODULE => "render",
        _ => "modeling",
    }
    .to_string()
}

#[derive(Default)]
struct Names {
    from_uuid: HashMap<Uuid, String>,
    /// The module of each data a creation named.
    module_of: HashMap<Uuid, String>,
    /// Each entry converted on its writer, by its content.
    converted: HashMap<String, LogEntry>,
    registry: Option<std::rc::Rc<ModuleRegistry>>,
}

thread_local! {
    static NAMES: RefCell<Names> = RefCell::default();
    /// What was checked of real projects between snapshots, by what, branch, viewer, user and heads.
    /// Projects with the same heads hold the same entries, so they share the work whatever order the
    /// entries came in. A snapshot checks each project on its own.
    static DONE: RefCell<HashMap<String, String>> = RefCell::default();
}

/// Whether `key` is new in this world, noting it.
pub fn first(key: String) -> bool {
    DONE.with(|d| d.borrow_mut().insert(key, String::new()).is_none())
}

/// What `f` computes for `key`, computed once per world.
pub fn once(key: String, f: impl FnOnce() -> String) -> String {
    if let Some(done) = DONE.with(|d| d.borrow().get(&key).cloned()) {
        return done;
    }
    let out = f();
    DONE.with(|d| d.borrow_mut().insert(key, out.clone()));
    out
}

thread_local! {
    /// Views are checked at every this many lengths of a log, and at every snapshot.
    static EVERY: std::cell::Cell<usize> = const { std::cell::Cell::new(1) };
    static SNAPSHOT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Checks views against the real project only at every `n`th length of a log and at snapshots,
/// for the longest random runs. Deliveries are always checked.
pub fn check_every(n: usize) {
    EVERY.with(|e| e.set(n));
}

/// Whether the views of a log of `len` entries are checked.
pub fn checks_at(len: usize) -> bool {
    SNAPSHOT.with(std::cell::Cell::get) || len.is_multiple_of(EVERY.with(std::cell::Cell::get))
}

/// Runs `f`, a snapshot, with every view checked.
pub fn in_snapshot<T>(f: impl FnOnce() -> T) -> T {
    SNAPSHOT.with(|s| s.set(true));
    let out = f();
    SNAPSHOT.with(|s| s.set(false));
    out
}

/// Forgets the conversions and modules of the worlds of earlier seeds.
pub fn reset() {
    NAMES.with(|n| {
        let mut n = n.borrow_mut();
        n.converted.clear();
        n.module_of.clear();
    });
    DONE.with(|d| d.borrow_mut().clear());
    TAINTED.with(|t| t.set(false));
}

pub fn reg() -> std::rc::Rc<ModuleRegistry> {
    NAMES.with(|n| {
        let mut n = n.borrow_mut();
        std::rc::Rc::clone(
            n.registry
                .get_or_insert_with(|| std::rc::Rc::new(registry())),
        )
    })
}

/// The id of a name: the nil id for Main and the `local` user, its bytes for a short name, so
/// sessions sort as their names do, else an id derived from it.
pub fn id_of(name: &str) -> Uuid {
    let id = if name == MAIN || name == LOCAL {
        Uuid::nil()
    } else if name.len() <= 16 {
        let mut bytes = [0u8; 16];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        Uuid::from_bytes(bytes)
    } else {
        Uuid::new_v5(&Uuid::NAMESPACE_OID, name.as_bytes())
    };
    NAMES.with(|n| {
        n.borrow_mut()
            .from_uuid
            .entry(id)
            .or_insert_with(|| name.to_string());
    });
    id
}

pub fn name_of(id: Uuid) -> String {
    NAMES.with(|n| {
        n.borrow()
            .from_uuid
            .get(&id)
            .cloned()
            .unwrap_or_else(|| id.to_string())
    })
}

pub fn session(name: &str) -> SessionId {
    SessionId::from_uuid(id_of(name))
}

pub fn branch(name: &str) -> BranchId {
    BranchId::from_uuid(id_of(name))
}

pub fn doc(name: &str) -> DocumentId {
    DocumentId::from_uuid(id_of(name))
}

pub fn user(name: &str) -> UserId {
    UserId::from_uuid(id_of(name))
}

pub fn key(k: &Key) -> LogKey {
    LogKey {
        lamport: k.clock,
        session: session(&k.session),
    }
}

pub fn unkey(k: &LogKey) -> Key {
    Key::new(k.lamport, &name_of(k.session.uuid()))
}

/// The id of a data: the fixed id for a name `root/owner/purpose` of the prototype, else its
/// name's.
pub fn data(name: &str) -> DataId {
    let parts: Vec<&str> = name.split('/').collect();
    if let [root, owner, purpose] = parts[..] {
        if [BRANCH_LIST, MATERIAL_LIBRARY, RENDER_SETUP].contains(&purpose) {
            let owner = (owner != "project").then(|| doc(owner));
            let id = fixed_id(id_of(root), owner, purpose);
            let module = match purpose {
                BRANCH_LIST => "branches",
                MATERIAL_LIBRARY => "materials",
                _ => "render",
            };
            NAMES.with(|n| {
                let mut n = n.borrow_mut();
                n.from_uuid
                    .entry(id.uuid())
                    .or_insert_with(|| name.to_string());
                n.module_of
                    .entry(id.uuid())
                    .or_insert_with(|| module.to_string());
            });
            return id;
        }
    }
    DataId::from_uuid(id_of(name))
}

fn module_of_data(id: DataId) -> ModuleId {
    NAMES.with(|n| {
        n.borrow()
            .module_of
            .get(&id.uuid())
            .map_or_else(ModuleId::from_module::<Modeling>, |m| module_id(m))
    })
}

fn tvalue(v: &Value) -> TValue {
    match v {
        Value::Num(n) => TValue::Num(*n),
        Value::Expr(e) => TValue::Expr(e.clone()),
        Value::Text(t) => TValue::Text(t.clone()),
        Value::Ref(r) => TValue::Ref(data(r)),
    }
}

fn value(v: &TValue) -> Value {
    match v {
        TValue::Num(n) => Value::Num(*n),
        TValue::Expr(e) => Value::Expr(e.clone()),
        TValue::Text(t) => Value::Text(t.clone()),
        TValue::Ref(r) => Value::Ref(name_of(r.uuid())),
    }
}

/// A transaction of the module of `id`.
fn transaction(id: DataId, args: FieldArgs, user: bool) -> Change {
    let module = module_of_data(id);
    macro_rules! of {
        ($m:ty) => {
            if user {
                Change::new_user_transaction::<$m>(id, args)
            } else {
                Change::new_transaction::<$m>(id, args)
            }
        };
    }
    match module {
        m if m == BRANCHES_MODULE => of!(Branches),
        m if m == MATERIALS_MODULE => of!(Materials),
        m if m == RENDER_SETUP_MODULE => of!(Render),
        _ => of!(Modeling),
    }
}

fn choice(id: DataId, field: &str, settles: Vec<LogKey>, args: FieldArgs) -> Change {
    let target = json!(field);
    match module_of_data(id) {
        m if m == BRANCHES_MODULE => Change::new_choice::<Branches>(id, target, settles, args),
        m if m == MATERIALS_MODULE => Change::new_choice::<Materials>(id, target, settles, args),
        m if m == RENDER_SETUP_MODULE => Change::new_choice::<Render>(id, target, settles, args),
        _ => Change::new_choice::<Modeling>(id, target, settles, args),
    }
}

/// Records the module of `id` at its first creation, which later transactions on it name.
fn record_module(id: DataId, module: &str) {
    NAMES.with(|n| {
        n.borrow_mut()
            .module_of
            .entry(id.uuid())
            .or_insert_with(|| module.to_string());
    });
}

/// The fields `writer` shows for `source` on `branch` at the history `taken`.
fn pinned(
    writer: Option<&Project>,
    source: DataId,
    on: BranchId,
    taken: &[LogKey],
) -> Option<(ModuleId, BTreeMap<String, TValue>)> {
    let view = writer?
        .view_at_history(&reg(), on, taken, UserId::local())
        .expect("registered");
    let d = fields_of(&view, source)?;
    Some(d)
}

fn changes(ops: &[Op], user: bool, writer: Option<&Project>) -> Vec<Change> {
    let mut out = Vec::new();
    for op in ops {
        match op {
            Op::CreateDocument {
                doc: d,
                path,
                primary,
            } => out.push(Change::CreateDocument {
                id: doc(d),
                path: Path::new(path.clone()).expect("a path"),
                primary: data(primary),
            }),
            Op::DeleteDocument(d) => out.push(Change::DeleteDocument(doc(d))),
            Op::RenameDocument { doc: d, name } => out.push(Change::RenameDocument {
                id: doc(d),
                new_name: name.clone(),
            }),
            Op::CreateData { id, module, owner } => {
                record_module(data(id), module);
                out.push(Change::CreateData {
                    id: data(id),
                    module: module_id(module),
                    owner: owner.as_deref().map(doc),
                });
            }
            Op::EnsureData {
                id,
                module,
                owner,
                purpose,
            } => {
                record_module(data(id), module);
                out.push(Change::EnsureData {
                    id: data(id),
                    module: module_id(module),
                    owner: owner.as_deref().map(doc),
                    purpose: purpose.clone(),
                });
            }
            Op::DeleteData(id) => out.push(Change::DeleteData(data(id))),
            Op::Set {
                data: d,
                field,
                value,
            } => out.push(transaction(
                data(d),
                FieldArgs::Set {
                    field: field.clone(),
                    value: tvalue(value),
                },
                user,
            )),
            Op::Add {
                data: d,
                field,
                amount,
            } => out.push(transaction(
                data(d),
                FieldArgs::Add {
                    field: field.clone(),
                    amount: *amount,
                },
                user,
            )),
            Op::Record {
                data: d,
                field,
                text,
            } => out.push(transaction(
                data(d),
                FieldArgs::Record {
                    field: field.clone(),
                    text: text.clone(),
                },
                user,
            )),
            Op::Unset { data: d, field } => out.push(transaction(
                data(d),
                FieldArgs::Unset {
                    field: field.clone(),
                },
                user,
            )),
            Op::Forget {
                data: d,
                field,
                text,
            } => out.push(transaction(
                data(d),
                FieldArgs::Forget {
                    field: field.clone(),
                    text: text.clone(),
                },
                user,
            )),
            Op::Resolve {
                data: d,
                field,
                settles,
                value,
            } => out.push(choice(
                data(d),
                field,
                settles.iter().map(key).collect(),
                FieldArgs::Set {
                    field: field.clone(),
                    value: tvalue(value),
                },
            )),
            Op::Duplicate {
                source,
                branch: b,
                taken,
                doc: d,
                path,
                map,
            } => {
                // The copy's render setup takes the id fixed for it.
                if let Some(writer) = writer {
                    let setup = data(&format!("{}/{d}/{RENDER_SETUP}", name_of(writer.root())));
                    record_module(setup, "render");
                }
                for (_, new) in map {
                    let new = data(new);
                    let module = NAMES.with(|n| n.borrow().module_of.get(&new.uuid()).cloned());
                    if module.is_none() {
                        record_module(new, "modeling");
                    }
                }
                out.push(Change::DuplicateDocument {
                    source: doc(source),
                    branch: branch(b),
                    taken: taken.iter().map(key).collect(),
                    document: doc(d),
                    path: Path::new(path.clone()).expect("a path"),
                    data: map.iter().map(|(a, b)| (data(a), data(b))).collect(),
                });
            }
            Op::Pin {
                pin,
                source,
                branch: b,
                taken,
            } => {
                let taken: Vec<LogKey> = taken.iter().map(key).collect();
                let got = pinned(writer, data(source), branch(b), &taken);
                if let Some((module, _)) = &got {
                    record_module(data(pin), &module_name(*module));
                    out.push(Change::CreateData {
                        id: data(pin),
                        module: *module,
                        owner: None,
                    });
                }
                out.push(transaction(
                    data(pin),
                    FieldArgs::Pin {
                        fields: got.map(|(_, fields)| fields),
                        branch: branch(b),
                        taken,
                    },
                    false,
                ));
            }
        }
    }
    out
}

/// The stored form of `entry`, as its writer `writer` converts it. A receiver takes the form its
/// writer made.
pub fn convert(entry: &Entry, writer: Option<&Project>) -> LogEntry {
    let id = format!("{entry:?}");
    if let Some(e) = NAMES.with(|n| n.borrow().converted.get(&id).cloned()) {
        return e;
    }
    let payload = match &entry.payload {
        Payload::NewSession {
            user: u,
            branch: b,
            root,
        } => LogPayload::NewSession {
            user: user(u),
            branch: branch(b),
            root: root.as_deref().map(id_of),
            name: None,
        },
        Payload::Changes(ops) => LogPayload::Changes(changes(ops, false, writer)),
        Payload::UserState(ops) => LogPayload::UserState(changes(ops, true, writer)),
        Payload::Undo => LogPayload::Undo,
        Payload::Redo => LogPayload::Redo,
        Payload::Merge { from, into, taken } => LogPayload::MergeBranch {
            from: branch(from),
            into: branch(into),
            taken: taken.as_ref().map(|t| t.iter().map(key).collect()),
        },
    };
    let scope = entry
        .scope
        .as_deref()
        .map(|s| if s == FORKS { FORKS_SCOPE } else { data(s) });
    let out = LogEntry::new(
        key(&entry.key),
        0,
        scope,
        entry.seen.as_ref().map(|s| s.iter().map(key).collect()),
        payload,
    );
    if writer.is_some() {
        NAMES.with(|n| n.borrow_mut().converted.insert(id, out.clone()));
    }
    out
}

/// The module and fields of `id` in `view`.
fn fields_of(view: &ProjectView, id: DataId) -> Option<(ModuleId, BTreeMap<String, TValue>)> {
    macro_rules! try_module {
        ($m:ty) => {
            if let Some(d) = view.open_data_by_id::<$m>(id) {
                return Some((ModuleId::from_module::<$m>(), d.persistent.fields.clone()));
            }
        };
    }
    try_module!(Modeling);
    try_module!(Branches);
    try_module!(Materials);
    try_module!(Render);
    None
}

fn user_fields_of(view: &ProjectView, id: DataId) -> BTreeMap<String, TValue> {
    macro_rules! try_module {
        ($m:ty) => {
            if let Some(d) = view.open_data_by_id::<$m>(id) {
                return d.persistent_user.fields.clone();
            }
        };
    }
    try_module!(Modeling);
    try_module!(Branches);
    try_module!(Materials);
    try_module!(Render);
    BTreeMap::new()
}

/// What the tests compare of a state: documents by path, data with module and fields, the user
/// state one viewer sees, and the reports of entries that could not apply.
#[derive(Debug, PartialEq, Eq)]
pub struct Shown {
    pub documents: BTreeMap<String, (String, String, Vec<String>)>,
    pub data: BTreeMap<String, (String, BTreeMap<String, Value>)>,
    pub user: BTreeMap<String, BTreeMap<String, Value>>,
    pub reports: Vec<(Key, &'static str)>,
}

fn path_of(d: &Document) -> String {
    match &d.name {
        Some(name) => {
            let folder = d.path.rsplit_once('/').map_or("", |(f, _)| f);
            format!("{folder}/{name}")
        }
        None => d.path.clone(),
    }
}

fn report_kind(text: &str) -> Option<&'static str> {
    if text.contains("exists as other data") {
        Some("other data")
    } else if text.contains("is missing at the taken history") {
        Some("missing source")
    } else if text.contains("is incomplete") {
        Some("incomplete copy")
    } else if text.contains("its name was taken") {
        Some("name taken")
    } else {
        None
    }
}

/// What the prototype's `state` shows to `viewer`.
pub fn shown_by_prototype(state: &State, viewer: &str) -> Shown {
    let documents = state
        .documents
        .iter()
        .map(|(id, d)| (id.clone(), (path_of(d), d.primary.clone(), d.data.clone())))
        .collect();
    let data = state
        .data
        .iter()
        .map(|(id, d): (&String, &Data)| {
            (
                id.clone(),
                (module_name(module_id(&d.module)), d.fields.clone()),
            )
        })
        .collect();
    let user = state
        .data
        .iter()
        .map(|(id, d)| (id.clone(), d.user_view(viewer)))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    let reports = state
        .reports
        .iter()
        .filter_map(|r| {
            let kind = report_kind(r)?;
            Some((parse_key(r), kind))
        })
        .collect();
    Shown {
        documents,
        data,
        user,
        reports,
    }
}

/// A key as `{:?}` writes it.
fn parse_key(text: &str) -> Key {
    let clock = text
        .split("clock: ")
        .nth(1)
        .and_then(|t| t.split(',').next())
        .and_then(|t| t.trim().parse().ok())
        .expect("a key with a clock");
    let session = text
        .split("session: \"")
        .nth(1)
        .and_then(|t| t.split('"').next())
        .expect("a key with a session");
    Key::new(clock, session)
}

/// What a real view shows.
pub fn shown_by_real(view: &ProjectView) -> Shown {
    let documents = view
        .documents()
        .map(|d| {
            (
                name_of(d.id.uuid()),
                (
                    d.path().map(|p| p.as_str().to_string()).unwrap_or_default(),
                    name_of(d.primary().uuid()),
                    d.data().iter().map(|id| name_of(id.uuid())).collect(),
                ),
            )
        })
        .collect();
    let mut data = BTreeMap::new();
    let mut user = BTreeMap::new();
    for id in view.data_ids() {
        if let Some((module, fields)) = fields_of(view, id) {
            data.insert(
                name_of(id.uuid()),
                (
                    module_name(module),
                    fields.iter().map(|(k, v)| (k.clone(), value(v))).collect(),
                ),
            );
            let u: BTreeMap<String, Value> = user_fields_of(view, id)
                .iter()
                .map(|(k, v)| (k.clone(), value(v)))
                .collect();
            if !u.is_empty() {
                user.insert(name_of(id.uuid()), u);
            }
        }
    }
    let reports = view
        .reports()
        .iter()
        .map(|r| match r {
            ViewReport::OtherData { entry, .. } => (unkey(entry), "other data"),
            ViewReport::MissingSource { entry, .. } => (unkey(entry), "missing source"),
            ViewReport::IncompleteCopy { entry, .. } => (unkey(entry), "incomplete copy"),
            ViewReport::UnknownKind { entry, .. } => (unkey(entry), "unknown kind"),
            ViewReport::FolderDeleted { entry, .. } => (unkey(entry), "folder deleted"),
            ViewReport::FolderGone { entry, .. } => (unkey(entry), "folder gone"),
            ViewReport::NameTaken { entry, .. } => (unkey(entry), "name taken"),
            ViewReport::FolderIntoItself { entry, .. } => (unkey(entry), "folder into itself"),
            ViewReport::NameNumbered { entry, .. } => (unkey(entry), "name numbered"),
        })
        .collect();
    Shown {
        documents,
        data,
        user,
        reports,
    }
}

/// The prototype's form of a real review item.
pub fn item(i: &ReviewItem) -> Item {
    let v = |j: &Json| value(&serde_json::from_value(j.clone()).expect("a value"));
    Item {
        branch: if i.branch == BranchId::main() {
            MAIN.to_string()
        } else {
            name_of(i.branch.uuid())
        },
        data: name_of(i.data.uuid()),
        field: i.target.as_str().expect("a field name").to_string(),
        keys: i.keys.iter().map(unkey).collect(),
        alternatives: i
            .alternatives
            .iter()
            .map(|(k, j)| (unkey(k), v(j)))
            .collect(),
        current: i.current.as_ref().map(v),
    }
}

thread_local! {
    static TAINTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a writer of `log`, or of any log seen before in this test, left out the previous
/// entry of its session from what its `seen` reaches. Only then do the prototype's histories,
/// one position per session, differ from the real ones, the entries its heads reach (decision
/// 5B). A pin or a copy carries what its writer saw at such a history to every peer.
pub fn faulty(log: &[LogEntry]) -> bool {
    if TAINTED.with(std::cell::Cell::get) {
        return true;
    }
    let out = faulty_log(log);
    if out {
        TAINTED.with(|t| t.set(true));
    }
    out
}

fn faulty_log(log: &[LogEntry]) -> bool {
    let by_key: BTreeMap<LogKey, &LogEntry> = log.iter().map(|e| (e.key(), e)).collect();
    let previous = |k: LogKey| {
        by_key
            .range(..k)
            .rev()
            .find(|(p, _)| p.session == k.session)
            .map(|(p, _)| *p)
    };
    let names = |e: &LogEntry| -> Vec<LogKey> {
        e.seen()
            .map_or_else(|| previous(e.key()).into_iter().collect(), <[_]>::to_vec)
    };
    log.iter().any(|e| {
        let (Some(seen), Some(prev)) = (e.seen(), previous(e.key())) else {
            return false;
        };
        let mut stack = seen.to_vec();
        let mut reached = std::collections::BTreeSet::new();
        while let Some(k) = stack.pop() {
            if k == prev {
                return false;
            }
            if let Some(entry) = by_key.get(&k) {
                if reached.insert(k) {
                    stack.extend(names(entry));
                }
            }
        }
        true
    })
}

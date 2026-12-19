//! The log entry of the prototype: today's entry plus what its writer had seen and what a merge,
//! a pin and a duplicate took.

use std::collections::BTreeMap;

/// A session. Names sort like the session ids of the real log.
pub type Sid = String;
pub type Branch = String;
pub type DataId = String;
pub type DocId = String;

pub const MAIN: &str = "main";

/// The scope of forks, which no tab undoes.
pub const FORKS: &str = "forks";

/// The project id the tests use unless a test makes a project of its own.
pub const PROJECT: &str = "P";

/// The user every entry of a build before user ids was written by, as `UserId::local` stores it.
pub const LOCAL: &str = "00000000-0000-0000-0000-000000000000";

/// The key of an entry, ordered by clock, then session.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub clock: u64,
    pub session: Sid,
}

impl Key {
    pub fn new(clock: u64, session: &str) -> Self {
        Self {
            clock,
            session: session.to_string(),
        }
    }
}

/// A stored value. Two writes compete by what they store, not by what it evaluates to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Value {
    Num(i64),
    /// The number another field of the same data holds.
    Expr(String),
    Text(String),
    /// A data of the project, which Duplicate remaps.
    Ref(DataId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    CreateDocument {
        doc: DocId,
        path: String,
        primary: DataId,
    },
    DeleteDocument(DocId),
    /// Today's rename: the document keeps its folder and takes `name`.
    RenameDocument {
        doc: DocId,
        name: String,
    },
    /// Today's creation: replaces data that exists and joins the owner again.
    CreateData {
        id: DataId,
        module: String,
        owner: Option<DocId>,
    },
    /// Creation of data with a fixed id: keeps what exists and joins the owner once.
    EnsureData {
        id: DataId,
        module: String,
        owner: Option<DocId>,
        purpose: String,
    },
    DeleteData(DataId),
    Set {
        data: DataId,
        field: String,
        value: Value,
    },
    Add {
        data: DataId,
        field: String,
        amount: i64,
    },
    /// A transaction of a module the prototype does not model, recorded by appending `text` to the
    /// field: the legacy reader turns real transactions into these. User state uses it to add a
    /// member to a set, such as a hidden part.
    Record {
        data: DataId,
        field: String,
        text: String,
    },
    /// Removes the field, as setting a step back to its default does in user state.
    Unset {
        data: DataId,
        field: String,
    },
    /// Removes the line `text` of the field, as showing a hidden part or removing a section does.
    Forget {
        data: DataId,
        field: String,
        text: String,
    },
    /// An explicit choice settling the competing writes `settles`, which also writes `value`.
    Resolve {
        data: DataId,
        field: String,
        settles: Vec<Key>,
        value: Value,
    },
    /// A copy of `source` as `branch` showed it at the history `taken`, under fresh ids.
    Duplicate {
        source: DocId,
        branch: Branch,
        taken: Vec<Key>,
        doc: DocId,
        path: String,
        map: Vec<(DataId, DataId)>,
    },
    /// `pin` holds the fields of `source` as `branch` showed them at the history `taken`.
    Pin {
        pin: DataId,
        source: DataId,
        branch: Branch,
        taken: Vec<Key>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Payload {
    /// `root` is the root of the project's fixed ids, recorded when the writer's history held
    /// none.
    NewSession {
        user: String,
        branch: Branch,
        root: Option<String>,
    },
    Changes(Vec<Op>),
    /// State of the writer's user: never undone, takes no undo slot, never competes. Its writes
    /// land in the user's own fields of the data.
    UserState(Vec<Op>),
    Undo,
    Redo,
    /// `taken` lists the heads of the reviewed history. `None` is a merge written before frozen
    /// history, which keeps today's rule.
    Merge {
        from: Branch,
        into: Branch,
        taken: Option<Vec<Key>>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: Key,
    /// The data whose undo history holds this entry, `None` for the project's own.
    pub scope: Option<DataId>,
    /// The heads of the history its writer had, `None` for an entry written before the field.
    pub seen: Option<Vec<Key>>,
    pub payload: Payload,
}

/// A history: per session the clock of the last entry it includes, with every entry of that
/// session before it.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cut(pub BTreeMap<Sid, u64>);

impl Cut {
    pub fn contains(&self, key: &Key) -> bool {
        self.0.get(&key.session).is_some_and(|&p| key.clock <= p)
    }

    pub fn join(&mut self, other: &Self) {
        for (s, &p) in &other.0 {
            let e = self.0.entry(s.clone()).or_insert(p);
            *e = (*e).max(p);
        }
    }

    pub fn insert(&mut self, key: &Key) {
        let e = self.0.entry(key.session.clone()).or_insert(key.clock);
        *e = (*e).max(key.clock);
    }
}

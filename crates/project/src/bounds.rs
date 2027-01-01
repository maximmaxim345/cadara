//! What a receiver refuses in an entry of another peer because of its size, judged from the
//! entry alone. Every text and number of an entry is looked at as it serializes, so the args of
//! every module, also of a later one, keep to the same bounds.

use crate::deep;
use crate::oplog::{Change, LogEntry};
use crate::receive::{changes, Invalid};
use crate::ModuleRegistry;
use serde::ser::{self, Serialize};
use std::fmt::Display;

/// The most bytes a text in an entry of another peer takes.
pub const MAX_TEXT: usize = 64 << 10;

/// The most files an entry brings another peer and the most bytes in them, past which a live
/// session ends.
pub const MAX_ENTRY_FILES: usize = 4096;
pub const MAX_ENTRY_FILE_BYTES: u64 = 1 << 30;

/// Whether one entry can bring another peer files of these `sizes`.
pub fn files_fit_an_entry(sizes: impl IntoIterator<Item = u64>) -> bool {
    let (files, bytes) = (sizes.into_iter()).fold((0, 0_u64), |(files, bytes), size| {
        (files + 1, bytes.saturating_add(size))
    });
    files <= MAX_ENTRY_FILES && bytes <= MAX_ENTRY_FILE_BYTES
}

/// The latest time an entry of another peer was written, the end of the year 9999 in milliseconds
/// since the Unix epoch. A system may fail to hold a much later one.
const MAX_WALL_CLOCK: u64 = 253_402_300_799_999;

/// The bound an entry passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum Passed {
    #[error("A text is longer than a receiver takes.")]
    Text,
    #[error("A number is not finite.")]
    NotFinite,
    #[error("Names nest deeper than a receiver takes.")]
    Nested,
    /// The entry does not serialize, so no peer can send it.
    #[error("The entry does not serialize.")]
    Unserializable,
}

/// The bound `entry` passes, of its texts and numbers first and then of the args of its modules
/// (`DataSection::check`). A module `reg` lacks is not asked.
pub fn past_bounds(entry: &LogEntry, reg: &ModuleRegistry) -> Option<Invalid> {
    if entry.wall_clock > MAX_WALL_CLOCK {
        return Some(Invalid::TimeTooLate);
    }
    if let Err(passed) = entry.serialize(Look::ALL) {
        return Some(match passed {
            Passed::Text => Invalid::TextTooLong,
            Passed::Nested => Invalid::NestedTooDeep,
            Passed::NotFinite | Passed::Unserializable => Invalid::NumberNotFinite,
        });
    }
    let checked = |change: &Change| match change {
        Change::Transaction { args, .. }
        | Change::Resolve {
            args: Some(args), ..
        } => reg.0.get(&args.module).map(|entry| (entry.check)(args)),
        Change::UserTransaction { args, .. } => reg
            .0
            .get(&args.module)
            .map(|entry| (entry.check_user)(args)),
        _ => None,
    };
    changes(entry)
        .iter()
        .find_map(|change| checked(change)?.err())
        .map(Invalid::Args)
}

impl ser::Error for Passed {
    fn custom<T: Display>(_: T) -> Self {
        Self::Unserializable
    }
}

/// Whether names in `change` nest deeper than a file is sure to open with ([`deep::MAX_NESTED`]).
pub fn nests_too_deep(change: &Change) -> bool {
    let look = Look {
        only_nesting: true,
        ..Look::ALL
    };
    change.serialize(look) == Err(Passed::Nested)
}

/// Walks a value without writing it.
#[derive(Clone, Copy)]
struct Look {
    /// Looks for [`Passed::Nested`] alone.
    only_nesting: bool,
    /// Whether the value stands at the key `parents`, where names may be folded to a text.
    in_parents: bool,
}

type Looked = Result<(), Passed>;

impl Look {
    const ALL: Self = Self {
        only_nesting: false,
        in_parents: false,
    };

    /// For the value at `key`.
    fn at(self, key: &str) -> Self {
        Self {
            in_parents: key == "parents",
            ..self
        }
    }

    const fn finite(self, number: bool) -> Looked {
        if number || self.only_nesting {
            Ok(())
        } else {
            Err(Passed::NotFinite)
        }
    }
}

macro_rules! nothing_to_check {
    ($($name:ident: $type:ty),*) => {
        $(fn $name(self, _: $type) -> Looked {
            Ok(())
        })*
    };
}

impl ser::Serializer for Look {
    type Ok = ();
    type Error = Passed;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    nothing_to_check!(
        serialize_bool: bool, serialize_char: char, serialize_bytes: &[u8],
        serialize_i8: i8, serialize_i16: i16, serialize_i32: i32, serialize_i64: i64,
        serialize_u8: u8, serialize_u16: u16, serialize_u32: u32, serialize_u64: u64,
        serialize_i128: i128, serialize_u128: u128, serialize_unit_struct: &'static str
    );

    fn serialize_f32(self, v: f32) -> Looked {
        self.finite(v.is_finite())
    }

    fn serialize_f64(self, v: f64) -> Looked {
        self.finite(v.is_finite())
    }

    fn serialize_str(self, v: &str) -> Looked {
        let names = deep::marked(v).filter(|_| self.in_parents);
        if names.is_some_and(deep::is_past_nesting) {
            Err(Passed::Nested)
        } else if self.only_nesting || v.len() <= MAX_TEXT || names.is_some_and(deep::folds_whole) {
            Ok(())
        } else {
            Err(Passed::Text)
        }
    }

    fn serialize_none(self) -> Looked {
        Ok(())
    }

    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Looked {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Looked {
        Ok(())
    }

    fn serialize_unit_variant(self, _: &'static str, _: u32, _: &'static str) -> Looked {
        Ok(())
    }

    fn serialize_newtype_struct<T: ?Sized + Serialize>(self, _: &'static str, value: &T) -> Looked {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        value: &T,
    ) -> Looked {
        value.serialize(self)
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Self, Passed> {
        Ok(self)
    }

    fn serialize_tuple(self, _: usize) -> Result<Self, Passed> {
        Ok(self)
    }

    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Self, Passed> {
        Ok(self)
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self, Passed> {
        Ok(self)
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Self, Passed> {
        Ok(self)
    }

    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self, Passed> {
        Ok(self)
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self, Passed> {
        Ok(self)
    }
}

macro_rules! look_at_each {
    ($($trait:ident: $method:ident($($key:ident)?)),*) => {
        $(impl ser::$trait for Look {
            type Ok = ();
            type Error = Passed;

            fn $method<T: ?Sized + Serialize>(
                &mut self,
                $($key: &'static str,)?
                value: &T,
            ) -> Looked {
                let key = [$($key,)? ""][0];
                value.serialize(self.at(key))
            }

            fn end(self) -> Looked {
                Ok(())
            }
        })*
    };
}

look_at_each!(
    SerializeSeq: serialize_element(),
    SerializeTuple: serialize_element(),
    SerializeTupleStruct: serialize_field(),
    SerializeTupleVariant: serialize_field(),
    SerializeStruct: serialize_field(name),
    SerializeStructVariant: serialize_field(name)
);

impl ser::SerializeMap for Look {
    type Ok = ();
    type Error = Passed;

    fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Looked {
        self.in_parents = false;
        key.serialize(*self)?;
        let key = serde_json::to_string(key).map_err(|_| Passed::Unserializable)?;
        self.in_parents = key == "\"parents\"";
        Ok(())
    }

    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Looked {
        value.serialize(*self)
    }

    fn end(self) -> Looked {
        Ok(())
    }
}

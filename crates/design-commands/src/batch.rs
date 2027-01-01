//! The wire carries references to checked evidence, never geometry or transactions.
use super::{sketch_edit::Target, valid_distance_mm};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_OPERATIONS: usize = 256;

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectionKind {
    Step,
    Body,
    Face,
    Edge,
    Vertex,
    Datum,
    Region,
    Lost,
    DrawingItem,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub snapshot: Uuid,
    pub document: Uuid,
    pub kind: SelectionKind,
    pub id: Uuid,
    pub path: Vec<Uuid>,
}

// A selection is a named record. Positional arrays would tie a saved
// tool call to the order of the fields in this source file.
impl<'de> Deserialize<'de> for Selection {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Object;
        impl<'de> serde::de::Visitor<'de> for Object {
            type Value = Selection;

            fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                out.write_str(texts::untranslated("a selection object"))
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                map: A,
            ) -> Result<Selection, A::Error> {
                #[derive(Deserialize)]
                #[serde(remote = "Selection", deny_unknown_fields)]
                struct Fields {
                    snapshot: Uuid,
                    document: Uuid,
                    kind: SelectionKind,
                    id: Uuid,
                    path: Vec<Uuid>,
                }
                Fields::deserialize(crate::named::fields(map, "kind"))
            }
        }
        input.deserialize_map(Object)
    }
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum StepTarget {
    Id(Uuid),
    Pick(Selection),
    Named {
        #[serde(rename = "ref")]
        alias: String,
    },
}

crate::named::commands! { "op",
pub enum Operation {
    DrawingEdit {
        document: Uuid,
        edit: super::drawing_edit::Edit,
        #[serde(rename = "as", default, deserialize_with = "alias")]
        output: Option<String>,
    },
    AssemblyEdit {
        document: Uuid,
        edit: super::assembly_edit::Edit,
        #[serde(rename = "as", default, deserialize_with = "alias")]
        output: Option<String>,
    },
    PartEdit {
        document: Uuid,
        /// A part modeled in the assembly of `document`, edited in place of the assembly. A name
        /// is one an earlier operation on that document gave the part.
        #[serde(default, deserialize_with = "present")]
        inline_part: Option<Target>,
        edit: super::part_edit::Edit,
        #[serde(rename = "as", default, deserialize_with = "alias")]
        output: Option<String>,
    },
    SketchEdit {
        document: Uuid,
        /// A part modeled in the assembly of `document`, edited in place of the assembly. A name
        /// is one an earlier operation on that document gave the part.
        #[serde(default, deserialize_with = "present")]
        inline_part: Option<Target>,
        edit: super::sketch_edit::Edit,
        #[serde(rename = "as", default, deserialize_with = "alias")]
        output: Option<String>,
    },
    ChangeExtrude {
        document: Uuid,
        step: StepTarget,
        distance_mm: f64,
        #[serde(rename = "as", default, deserialize_with = "alias")]
        output: Option<String>,
    },
}
}

fn alias<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

/// A present value, so null does not read like a field that was left out.
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Target>, D::Error> {
    Target::deserialize(d).map(Some)
}

/// The ID of a part modeled in an assembly. A name nobody resolved stands for the nil ID, which no
/// part has, and never for the assembly around it.
const fn part_id(part: Option<&Target>) -> Option<Uuid> {
    match part {
        None => None,
        Some(Target::Id(id)) => Some(*id),
        Some(Target::Named { .. }) => Some(Uuid::nil()),
    }
}

pub fn name(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
/// The data a command edits: a document, or a part modeled in its assembly.
pub type Place = (Uuid, Option<Uuid>);

impl Operation {
    /// Where the command edits. Its names and those of earlier commands stand for items there.
    #[must_use]
    pub const fn place(&self) -> Place {
        match self {
            Self::PartEdit {
                document,
                inline_part,
                ..
            }
            | Self::SketchEdit {
                document,
                inline_part,
                ..
            } => (*document, part_id(inline_part.as_ref())),
            Self::AssemblyEdit { document, .. }
            | Self::DrawingEdit { document, .. }
            | Self::ChangeExtrude { document, .. } => (*document, None),
        }
    }

    /// Whether the command gives what it makes a name for later ones.
    #[must_use]
    pub const fn names_output(&self) -> bool {
        match self {
            Self::PartEdit { output, .. }
            | Self::SketchEdit { output, .. }
            | Self::AssemblyEdit { output, .. }
            | Self::DrawingEdit { output, .. }
            | Self::ChangeExtrude { output, .. } => output.is_some(),
        }
    }

    /// Puts the ID in the place of a name given as `inline_part`. The name is one of the assembly
    /// around the part. Says whether an ID stands there now, or nothing.
    #[must_use]
    pub fn resolve_part(&mut self, mut resolve: impl FnMut(&str) -> Option<Uuid>) -> bool {
        let part = self.part_mut();
        part.is_none_or(|part| part.resolve(&mut resolve))
    }

    const fn part_mut(&mut self) -> Option<&mut Target> {
        match self {
            Self::PartEdit { inline_part, .. } | Self::SketchEdit { inline_part, .. } => {
                inline_part.as_mut()
            }
            _ => None,
        }
    }

    /// The part modeled in an assembly the command edits, as the caller names it.
    #[must_use]
    pub const fn inline_part(&self) -> Option<&Target> {
        match self {
            Self::PartEdit { inline_part, .. } | Self::SketchEdit { inline_part, .. } => {
                inline_part.as_ref()
            }
            _ => None,
        }
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        match self {
            Self::SketchEdit {
                document,
                inline_part,
                edit,
                output,
            } => {
                !document.is_nil()
                    && inline_part.as_ref().is_none_or(Target::valid)
                    && edit.valid()
                    && output.as_deref().is_none_or(name)
            }
            Self::PartEdit {
                document,
                inline_part,
                edit,
                output,
            } => {
                !document.is_nil()
                    && inline_part.as_ref().is_none_or(Target::valid)
                    && edit.valid()
                    && output.as_deref().is_none_or(name)
            }
            Self::AssemblyEdit {
                document,
                edit,
                output,
            } => !document.is_nil() && edit.valid() && output.as_deref().is_none_or(name),
            Self::DrawingEdit {
                document,
                edit,
                output,
            } => !document.is_nil() && edit.valid() && output.as_deref().is_none_or(name),
            Self::ChangeExtrude {
                document,
                step,
                distance_mm,
                output,
            } => {
                !document.is_nil()
                    && valid_distance_mm(*distance_mm)
                    && output.as_deref().is_none_or(name)
                    && match step {
                        StepTarget::Id(id) => !id.is_nil(),
                        StepTarget::Named { alias } => name(alias),
                        StepTarget::Pick(p) => {
                            !p.id.is_nil()
                                && !p.snapshot.is_nil()
                                && p.document == *document
                                && p.kind == SelectionKind::Step
                                && p.path.is_empty()
                        }
                    }
            }
        }
    }
}

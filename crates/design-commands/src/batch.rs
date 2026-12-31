//! The wire carries references to checked evidence, never geometry or transactions.
use super::valid_distance_mm;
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
        /// A part modeled in the assembly of `document`, edited in place of the assembly.
        #[serde(default, deserialize_with = "present")]
        inline_part: Option<Uuid>,
        edit: super::part_edit::Edit,
        #[serde(rename = "as", default, deserialize_with = "alias")]
        output: Option<String>,
    },
    SketchEdit {
        document: Uuid,
        /// A part modeled in the assembly of `document`, edited in place of the assembly.
        #[serde(default, deserialize_with = "present")]
        inline_part: Option<Uuid>,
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
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Uuid>, D::Error> {
    Uuid::deserialize(d).map(Some)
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
            } => (*document, *inline_part),
            Self::AssemblyEdit { document, .. }
            | Self::DrawingEdit { document, .. }
            | Self::ChangeExtrude { document, .. } => (*document, None),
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
                    && inline_part.is_none_or(|part| !part.is_nil())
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
                    && inline_part.is_none_or(|part| !part.is_nil())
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

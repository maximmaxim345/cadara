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
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub snapshot: Uuid,
    pub document: Uuid,
    pub kind: SelectionKind,
    pub id: Uuid,
    pub path: Vec<Uuid>,
}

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

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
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
        edit: super::part_edit::Edit,
        #[serde(rename = "as", default, deserialize_with = "alias")]
        output: Option<String>,
    },
    SketchEdit {
        document: Uuid,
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

fn alias<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}
pub fn name(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
impl Operation {
    #[must_use]
    pub fn valid(&self) -> bool {
        match self {
            Self::SketchEdit {
                document,
                edit,
                output,
            } => !document.is_nil() && edit.valid() && output.as_deref().is_none_or(name),
            Self::PartEdit {
                document,
                edit,
                output,
            } => !document.is_nil() && edit.valid() && output.as_deref().is_none_or(name),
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

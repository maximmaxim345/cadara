//! The wire carries references to checked evidence, never geometry or transactions.
use super::{valid_distance_mm, Error};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_OPERATIONS: usize = 256;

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
fn name(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
impl Operation {
    pub(super) fn valid(&self) -> bool {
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

impl Error {
    #[must_use]
    pub fn next(&self) -> &'static str {
        match self {
            Self::Invalid => texts::untranslated("Check the tool schema and required fields."),
            Self::Denied | Self::ReadOnly => {
                texts::untranslated("Check status and the approved branch and role.")
            }
            Self::Stale => {
                texts::untranslated("Read the latest snapshot and replace expired selections.")
            }
            Self::Reused => {
                texts::untranslated("Look up the original request before choosing a new ID.")
            }
            Self::Busy => texts::untranslated("Wait for pending work to finish and try again."),
            Self::Failed | Self::Design(_) => {
                texts::untranslated("Inspect the design and its issues before retrying.")
            }
            Self::TooLarge => texts::untranslated("Request fewer items or a smaller batch."),
            Self::Cancelled => texts::untranslated("Read the design before starting a new job."),
            Self::Operation { source, .. } => source.next(),
        }
    }

    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::Denied => "denied",
            Self::ReadOnly => "read_only",
            Self::Stale => "stale",
            Self::Reused => "reused",
            Self::Busy => "busy",
            Self::Failed => "failed",
            Self::Design(_) => "design",
            Self::TooLarge => "too_large",
            Self::Cancelled => "cancelled",
            Self::Operation { source, .. } => source.code(),
        }
    }
    #[must_use]
    pub fn at(self, index: usize) -> Self {
        Self::Operation {
            index,
            source: Box::new(self),
        }
    }
}

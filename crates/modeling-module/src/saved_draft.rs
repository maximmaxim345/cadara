//! The serialized form of a step draft, which recovery files keep, for `#[serde(with)]`.

use crate::body::PieceMark;
use crate::expression::Expression;
use crate::number::Input;
use crate::operation::ModelingOperation;
use crate::persistent_data::{ModelingTransaction, Step};
use crate::session_data::{Draft, DraftCheckpoint, DraftOrigin, StepSnapshot};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Cow;
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
struct SavedDraft<'a> {
    step: Cow<'a, Step>,
    origin: SavedOrigin<'a>,
    preview: bool,
    history: Vec<SavedCheckpoint<'a>>,
    redo: Vec<SavedCheckpoint<'a>>,
}

#[derive(Serialize, Deserialize)]
enum SavedOrigin<'a> {
    New {
        before: Option<Uuid>,
    },
    Edit {
        edits: Cow<'a, [ModelingTransaction]>,
    },
}

#[derive(Serialize, Deserialize)]
struct SavedCheckpoint<'a> {
    operation: Cow<'a, ModelingOperation>,
    name: Cow<'a, str>,
    expressions: Cow<'a, [(Input, Expression)]>,
    #[serde(default, skip_serializing_if = "<[_]>::is_empty")]
    piece_marks: Cow<'a, [PieceMark]>,
    edits: Cow<'a, [ModelingTransaction]>,
}

fn saved(draft: &Draft) -> SavedDraft<'_> {
    SavedDraft {
        step: Cow::Borrowed(&draft.item),
        origin: match &draft.origin {
            DraftOrigin::New(before) => SavedOrigin::New { before: *before },
            DraftOrigin::Edit { edits } => SavedOrigin::Edit {
                edits: Cow::Borrowed(edits),
            },
        },
        preview: draft.preview,
        history: draft.history.iter().map(saved_checkpoint).collect(),
        redo: draft.redo.iter().map(saved_checkpoint).collect(),
    }
}

fn saved_checkpoint(checkpoint: &DraftCheckpoint) -> SavedCheckpoint<'_> {
    SavedCheckpoint {
        operation: Cow::Borrowed(&checkpoint.snapshot.operation),
        name: Cow::Borrowed(&checkpoint.snapshot.name),
        expressions: Cow::Borrowed(&checkpoint.snapshot.expressions),
        piece_marks: Cow::Borrowed(&checkpoint.snapshot.piece_marks),
        edits: Cow::Borrowed(&checkpoint.edits),
    }
}

fn loaded(saved: SavedDraft<'_>) -> Draft {
    Draft {
        item: saved.step.into_owned(),
        origin: match saved.origin {
            SavedOrigin::New { before } => DraftOrigin::New(before),
            SavedOrigin::Edit { edits } => DraftOrigin::Edit {
                edits: edits.into_owned(),
            },
        },
        preview: saved.preview,
        history: saved.history.into_iter().map(loaded_checkpoint).collect(),
        redo: saved.redo.into_iter().map(loaded_checkpoint).collect(),
    }
}

fn loaded_checkpoint(saved: SavedCheckpoint<'_>) -> DraftCheckpoint {
    DraftCheckpoint {
        snapshot: StepSnapshot {
            operation: saved.operation.into_owned(),
            name: saved.name.into_owned(),
            expressions: saved.expressions.into_owned(),
            piece_marks: saved.piece_marks.into_owned(),
        },
        edits: saved.edits.into_owned(),
    }
}

/// Writes `draft` in its serialized form.
///
/// # Errors
/// Returns the serializer's error.
pub fn serialize<S: Serializer>(draft: &Draft, serializer: S) -> Result<S::Ok, S::Error> {
    saved(draft).serialize(serializer)
}

/// Reads a draft written by [`serialize`].
///
/// # Errors
/// Returns the deserializer's error.
pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Draft, D::Error> {
    SavedDraft::deserialize(deserializer).map(loaded)
}

/// [`serialize`] and [`deserialize`] of a draft that may be absent.
pub mod option {
    use super::{loaded, saved, Draft, SavedDraft};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    /// Writes `draft` in its serialized form, `None` as null.
    ///
    /// # Errors
    /// Returns the serializer's error.
    pub fn serialize<S: Serializer>(
        draft: &Option<Draft>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        draft.as_ref().map(saved).serialize(serializer)
    }

    /// Reads a draft written by [`serialize`].
    ///
    /// # Errors
    /// Returns the deserializer's error.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Draft>, D::Error> {
        Option::<SavedDraft>::deserialize(deserializer).map(|draft| draft.map(loaded))
    }
}

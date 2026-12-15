//! The serialized form of an assembly draft, which recovery files keep.

use crate::assembly::AssemblyTransaction;
use crate::session::{AssemblyDraft, DraftCheckpoint, DraftItem, DraftOrigin, ItemDraft};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Cow;

#[derive(Serialize, Deserialize)]
struct SavedDraft<'a> {
    item: Cow<'a, DraftItem>,
    origin: SavedOrigin<'a>,
    preview: bool,
    history: Vec<SavedCheckpoint<'a>>,
    redo: Vec<SavedCheckpoint<'a>>,
    #[serde(default)]
    parameters_only: bool,
}

#[derive(Serialize, Deserialize)]
enum SavedOrigin<'a> {
    New,
    Edit {
        edits: Cow<'a, [AssemblyTransaction]>,
    },
}

#[derive(Serialize, Deserialize)]
struct SavedCheckpoint<'a> {
    item: Cow<'a, DraftItem>,
    edits: Cow<'a, [AssemblyTransaction]>,
}

fn saved(draft: &AssemblyDraft) -> SavedDraft<'_> {
    let AssemblyDraft {
        draft,
        parameters_only,
    } = draft;
    SavedDraft {
        item: Cow::Borrowed(&draft.item),
        origin: match &draft.origin {
            DraftOrigin::New(()) => SavedOrigin::New,
            DraftOrigin::Edit { edits } => SavedOrigin::Edit {
                edits: Cow::Borrowed(edits),
            },
        },
        preview: draft.preview,
        history: draft.history.iter().map(saved_checkpoint).collect(),
        redo: draft.redo.iter().map(saved_checkpoint).collect(),
        parameters_only: *parameters_only,
    }
}

fn saved_checkpoint(checkpoint: &DraftCheckpoint) -> SavedCheckpoint<'_> {
    SavedCheckpoint {
        item: Cow::Borrowed(&checkpoint.snapshot),
        edits: Cow::Borrowed(&checkpoint.edits),
    }
}

fn loaded(saved: SavedDraft<'_>) -> AssemblyDraft {
    AssemblyDraft {
        draft: ItemDraft {
            item: saved.item.into_owned(),
            origin: match saved.origin {
                SavedOrigin::New => DraftOrigin::New(()),
                SavedOrigin::Edit { edits } => DraftOrigin::Edit {
                    edits: edits.into_owned(),
                },
            },
            preview: saved.preview,
            history: saved.history.into_iter().map(loaded_checkpoint).collect(),
            redo: saved.redo.into_iter().map(loaded_checkpoint).collect(),
        },
        parameters_only: saved.parameters_only,
    }
}

fn loaded_checkpoint(saved: SavedCheckpoint<'_>) -> DraftCheckpoint {
    DraftCheckpoint {
        snapshot: saved.item.into_owned(),
        edits: saved.edits.into_owned(),
    }
}

impl Serialize for AssemblyDraft {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        saved(self).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for AssemblyDraft {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        SavedDraft::deserialize(deserializer).map(loaded)
    }
}

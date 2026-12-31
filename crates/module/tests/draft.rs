use module::draft::{Checkpoint, Draft, Drafted, Origin};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct Note {
    id: u32,
    text: String,
    size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Edit {
    Text { note: u32, text: String },
    Size { note: u32, size: u32 },
}

impl Edit {
    const fn note(&self) -> u32 {
        match self {
            Self::Text { note, .. } | Self::Size { note, .. } => *note,
        }
    }
}

impl Drafted for Note {
    type Edit = Edit;
    type Snapshot = Self;
    type Place = Option<u32>;

    fn apply(&mut self, edit: &Edit) {
        if edit.note() != self.id {
            return;
        }
        match edit {
            Edit::Text { text, .. } => self.text.clone_from(text),
            Edit::Size { size, .. } => self.size = *size,
        }
    }

    fn supersedes(later: &Edit, earlier: &Edit) -> bool {
        later.note() == earlier.note()
            && std::mem::discriminant(later) == std::mem::discriminant(earlier)
    }

    fn snapshot(&self) -> Self {
        self.clone()
    }

    fn restore(&mut self, snapshot: Self) {
        *self = snapshot;
    }

    fn rebase(snapshot: &mut Self, replayed: Self) {
        *snapshot = replayed;
    }

    /// A note is no smaller than its text.
    fn settle(&self) -> Vec<Edit> {
        let least = u32::try_from(self.text.len()).unwrap();
        let edit = |size| Edit::Size {
            note: self.id,
            size,
        };
        (self.size < least)
            .then(|| edit(least))
            .into_iter()
            .collect()
    }
}

fn note(text: &str, size: u32) -> Note {
    Note {
        id: 1,
        text: text.to_owned(),
        size,
    }
}

fn text(text: &str) -> Edit {
    Edit::Text {
        note: 1,
        text: text.to_owned(),
    }
}

const fn size(size: u32) -> Edit {
    Edit::Size { note: 1, size }
}

fn editing(committed: &Note) -> Draft<Note> {
    Draft {
        item: committed.clone(),
        origin: Origin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }
}

/// An edit draft of "a" at size 1 that set the text to "b", then the size to 2 in a second batch.
fn two_batches() -> Draft<Note> {
    let mut draft = editing(&note("a", 1));
    draft.checkpoint();
    draft.edit(text("b"));
    draft.checkpoint();
    draft.edit(size(2));
    draft
}

#[test]
fn copying_recent_checkpoints_only_allocates_for_the_retained_steps() {
    let mut draft = editing(&note("a", 1));
    for n in 2..=301 {
        draft.checkpoint();
        draft.edit(size(n));
    }
    for _ in 0..120 {
        draft.undo();
    }

    let kept = draft.clone_with_recent_checkpoints(50);
    assert_eq!(kept.history, draft.history[130..]);
    assert_eq!(kept.redo, draft.redo[70..]);
    assert_eq!(kept.history.capacity(), 50);
    assert_eq!(kept.redo.capacity(), 50);
    assert_eq!(kept.item, draft.item);
    assert_eq!(kept.origin, draft.origin);
}

#[test]
fn a_draft_round_trips_through_its_derived_serde_form() {
    let mut draft = two_batches();
    draft.undo();
    let value = serde_json::to_value(&draft).unwrap();
    assert_eq!(
        value,
        json!({
            "item": {"id": 1, "text": "b", "size": 1},
            "origin": {"Edit": {"edits": [{"Text": {"note": 1, "text": "b"}}]}},
            "preview": true,
            "history": [{"snapshot": {"id": 1, "text": "a", "size": 1}, "edits": []}],
            "redo": [{
                "snapshot": {"id": 1, "text": "b", "size": 2},
                "edits": [{"Text": {"note": 1, "text": "b"}}, {"Size": {"note": 1, "size": 2}}]
            }],
        })
    );
    assert_eq!(serde_json::from_value::<Draft<Note>>(value).unwrap(), draft);
}

#[test]
fn a_new_draft_saves_its_place() {
    let draft = Draft {
        item: note("a", 1),
        origin: Origin::New(Some(7)),
        preview: false,
        history: vec![],
        redo: vec![],
    };
    let value = serde_json::to_value(&draft).unwrap();
    assert_eq!(value["origin"], json!({"New": 7}));
    assert_eq!(serde_json::from_value::<Draft<Note>>(value).unwrap(), draft);
}

#[test]
fn undo_restores_the_item_and_the_recorded_edits_of_the_checkpoint() {
    let mut draft = two_batches();
    draft.undo();
    assert_eq!(draft.item, note("b", 1));
    assert_eq!(
        draft.origin,
        Origin::Edit {
            edits: vec![text("b")]
        }
    );
    assert_eq!(draft.history.len(), 1);
}

#[test]
fn a_dropped_batch_leaves_no_redo() {
    let mut draft = two_batches();
    draft.drop_batch();
    let mut undone = two_batches();
    undone.undo();
    assert_eq!(draft.item, undone.item);
    assert_eq!(draft.origin, undone.origin);
    assert_eq!(draft.history, undone.history);
    assert!(draft.redo.is_empty());
}

#[test]
fn redo_reapplies_the_undone_batch() {
    let mut draft = two_batches();
    draft.undo();
    draft.redo();
    assert_eq!(draft.item, note("b", 2));
    assert_eq!(
        draft.origin,
        Origin::Edit {
            edits: vec![text("b"), size(2)]
        }
    );
    assert!(draft.redo.is_empty());
}

#[test]
fn an_edit_after_undo_drops_the_redo() {
    let mut draft = two_batches();
    draft.undo();
    draft.edit(size(3));
    assert!(draft.redo.is_empty());
}

#[test]
fn a_later_edit_of_the_same_field_replaces_the_recorded_one() {
    let mut draft = editing(&note("a", 1));
    draft.edit(size(2));
    draft.edit(text("b"));
    draft.edit(size(3));
    assert_eq!(
        draft.origin,
        Origin::Edit {
            edits: vec![text("b"), size(3)]
        }
    );
}

#[test]
fn rebasing_replays_the_edits_of_the_item_and_each_checkpoint_onto_the_committed_item() {
    let mut draft = two_batches();
    draft.undo();
    let (draft, fits) = draft.rebased_onto(Some(&note("z", 9)));
    assert!(fits);
    assert_eq!(draft.item, note("b", 9));
    assert_eq!(
        draft.history,
        vec![Checkpoint {
            snapshot: note("z", 9),
            edits: vec![]
        }]
    );
    assert_eq!(draft.redo[0].snapshot, note("b", 2));
}

#[test]
fn rebasing_settles_what_the_edits_give_on_another_item_and_records_it() {
    let mut draft = editing(&note("a", 9));
    draft.edit(text("four"));
    let (same, _) = draft.clone().rebased_onto(Some(&note("a", 9)));
    assert_eq!(same, draft);

    draft.checkpoint();
    draft.edit(text("eleven"));
    let (draft, _) = draft.rebased_onto(Some(&note("a", 2)));
    assert_eq!(draft.item, note("eleven", 6));
    assert_eq!(
        draft.origin,
        Origin::Edit {
            edits: vec![text("eleven"), size(6)]
        }
    );
    assert_eq!(draft.history[0].snapshot, note("four", 4));
    assert_eq!(draft.history[0].edits, vec![text("four"), size(4)]);
    let again = draft.clone().rebased_onto(Some(&note("a", 2)));
    assert_eq!(again, (draft, true));
}

#[test]
fn rebasing_onto_an_item_without_edits_of_its_own_settles_nothing() {
    let draft = editing(&note("a", 9));
    let (draft, _) = draft.rebased_onto(Some(&note("four", 2)));
    assert_eq!(draft.item, note("four", 2));
    assert_eq!(draft.origin, Origin::Edit { edits: vec![] });
}

#[test]
fn rebasing_onto_a_vanished_item_makes_the_draft_new_with_its_undo_steps() {
    let (draft, fits) = two_batches().rebased_onto(None);
    assert!(!fits);
    assert_eq!(draft.origin, Origin::New(None));
    assert_eq!(draft.item, note("b", 2));
    assert_eq!(draft.history.len(), 2);
}

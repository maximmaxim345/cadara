use crate::persistent_data::{Create, ModelingTransaction, Rename, Step};
use module::DataSection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

/// The active sketch-editing tool.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SketchTool {
    #[default]
    Select,
    Line,
    Rectangle,
    Circle,
    Arc,
    Trim,
    Extend,
    /// A constraint armed for picking its entities.
    Constrain(ConstraintKind),
}

/// A toolbar constraint, which creates different constraint types depending on the picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ConstraintKind {
    Dimension,
    Coincident,
    Horizontal,
    Vertical,
    Parallel,
    Perpendicular,
    Tangent,
    Equal,
    Midpoint,
    Symmetric,
}

/// Where this session's design walk stops: the rollback bar of the tree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Rollback {
    /// Build every step.
    #[default]
    End,
    /// Build steps up to and including this one.
    After(Uuid),
    /// Build nothing.
    Start,
}

impl Rollback {
    /// The bar that rolls back the same steps of `after` as this bar does of `before`, where the new order allows.
    #[must_use]
    pub fn carried_over(self, before: &[Step], after: &[Step]) -> Self {
        let cursor = match self {
            Self::End => return self,
            Self::Start => 0,
            Self::After(id) => before
                .iter()
                .position(|s| s.id == id)
                .map_or(before.len(), |i| i + 1),
        };
        let rolled_back: BTreeSet<Uuid> = before[cursor..].iter().map(|s| s.id).collect();
        let built = after
            .iter()
            .take_while(|s| !rolled_back.contains(&s.id))
            .count();
        if built == after.len() {
            Self::End
        } else if built == 0 {
            Self::Start
        } else {
            Self::After(after[built - 1].id)
        }
    }
}

/// A step open in its dialog, previewed by the walk but not in the model until accepted.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Draft {
    pub step: Step,
    pub origin: DraftOrigin,
    /// Whether the walk includes the draft, off while picking upstream edges.
    pub preview: bool,
    /// States before each undoable edit batch, newest last.
    #[serde(default)]
    pub history: Vec<DraftCheckpoint>,
}

/// The draft as it was before one edit batch.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DraftCheckpoint {
    pub operation: crate::operation::ModelingOperation,
    /// Length of the recorded edits of an edited step at that point.
    pub edits: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DraftOrigin {
    /// A new step, inserted before `before` or appended on accept.
    New { before: Option<Uuid> },
    /// A committed step, with the edits to commit on accept.
    Edit { edits: Vec<ModelingTransaction> },
}

impl Draft {
    /// Puts the draft into `steps`: inserted when new, replacing its step when edited.
    pub fn splice_into(&self, steps: &mut Vec<Step>) {
        match &self.origin {
            DraftOrigin::New { before } => {
                let pos = before
                    .and_then(|b| steps.iter().position(|s| s.id == b))
                    .unwrap_or(steps.len());
                steps.insert(pos, self.step.clone());
            }
            DraftOrigin::Edit { .. } => {
                if let Some(slot) = steps.iter_mut().find(|s| s.id == self.step.id) {
                    *slot = self.step.clone();
                }
            }
        }
    }

    /// The persistent and session changes that accept this draft as one batch.
    #[must_use]
    pub fn accept(
        &self,
        committed: Option<&Step>,
        rollback: Rollback,
    ) -> (Vec<ModelingTransaction>, Vec<SessionChange>) {
        let mut session = vec![];
        let transactions = match &self.origin {
            DraftOrigin::New { before } => {
                // A step created in a rolled-back tree keeps the bar right after it.
                if rollback != Rollback::End {
                    session.push(SessionChange::SetRollback(Rollback::After(self.step.id)));
                }
                vec![ModelingTransaction::Create(Create {
                    id: self.step.id,
                    before: *before,
                    name: self.step.name.clone(),
                    operation: self.step.operation.clone(),
                })]
            }
            DraftOrigin::Edit { edits } => committed.map_or_else(Vec::new, |step| {
                let mut txs = if step.operation == self.step.operation {
                    vec![]
                } else {
                    edits.clone()
                };
                if step.name != self.step.name {
                    txs.push(ModelingTransaction::Rename(Rename {
                        id: self.step.id,
                        new_name: self.step.name.clone(),
                    }));
                }
                txs
            }),
        };
        session.push(SessionChange::CloseDraft);
        (transactions, session)
    }
}

/// Per-session editing context, not persisted and not undo-tracked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionData {
    /// Sketch step currently being edited, `None` in model mode.
    pub active_sketch: Option<Uuid>,
    pub active_tool: SketchTool,
    /// Steps (sketches, datum planes) hidden in the 3D view.
    pub hidden_steps: BTreeSet<Uuid>,
    /// Parts hidden in the 3D view and left out of picking.
    pub hidden_parts: BTreeSet<crate::body::PartId>,
    /// Rollback bar position of this session's design tree.
    pub rollback: Rollback,
    /// Step open in its dialog, `None` when no dialog is open.
    pub draft: Option<Draft>,
}

impl SessionData {
    /// The step as this session sees it: the draft version while drafting.
    #[must_use]
    pub fn step<'a>(&'a self, steps: &'a [Step], id: Uuid) -> Option<&'a Step> {
        self.draft
            .as_ref()
            .map(|d| &d.step)
            .filter(|s| s.id == id)
            .or_else(|| steps.iter().find(|s| s.id == id))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SessionChange {
    EnterSketch(Uuid),
    LeaveSketch,
    SetTool(SketchTool),
    ToggleStepVisibility(Uuid),
    TogglePartVisibility(crate::body::PartId),
    SetRollback(Rollback),
    OpenDraft(Draft),
    EditDraft(ModelingTransaction),
    /// Starts an undoable edit batch: the following edits undo together.
    CheckpointDraft,
    /// Reverts the draft to its newest checkpoint.
    UndoDraft,
    RenameDraft(String),
    SetDraftPreview(bool),
    CloseDraft,
}

impl DataSection for SessionData {
    type Args = SessionChange;

    fn apply(&mut self, args: Self::Args) {
        match args {
            SessionChange::EnterSketch(id) => self.active_sketch = Some(id),
            SessionChange::LeaveSketch => {
                self.active_sketch = None;
                self.active_tool = SketchTool::Select;
            }
            SessionChange::SetTool(tool) => self.active_tool = tool,
            SessionChange::ToggleStepVisibility(id) => {
                if !self.hidden_steps.remove(&id) {
                    self.hidden_steps.insert(id);
                }
            }
            SessionChange::TogglePartVisibility(id) => {
                if !self.hidden_parts.remove(&id) {
                    self.hidden_parts.insert(id);
                }
            }
            SessionChange::SetRollback(rollback) => self.rollback = rollback,
            SessionChange::OpenDraft(draft) => self.draft = Some(draft),
            SessionChange::EditDraft(edit) => {
                if let Some(draft) = &mut self.draft {
                    draft.step.apply_edit(edit.clone());
                    let batch_start = draft.history.last().map_or(0, |c| c.edits);
                    if let DraftOrigin::Edit { edits } = &mut draft.origin {
                        // A drag sends a placement per frame, the batch keeps the last one.
                        let in_batch = edits.len() > batch_start;
                        match edits.last_mut() {
                            Some(last) if in_batch && is_placement(last) && is_placement(&edit) => {
                                *last = edit;
                            }
                            _ => edits.push(edit),
                        }
                    }
                }
            }
            SessionChange::CheckpointDraft => {
                if let Some(draft) = &mut self.draft {
                    let edits = match &draft.origin {
                        DraftOrigin::New { .. } => 0,
                        DraftOrigin::Edit { edits } => edits.len(),
                    };
                    draft.history.push(DraftCheckpoint {
                        operation: draft.step.operation.clone(),
                        edits,
                    });
                }
            }
            SessionChange::UndoDraft => {
                if let Some(draft) = &mut self.draft {
                    if let Some(checkpoint) = draft.history.pop() {
                        draft.step.operation = checkpoint.operation;
                        if let DraftOrigin::Edit { edits } = &mut draft.origin {
                            edits.truncate(checkpoint.edits);
                        }
                    }
                }
            }
            SessionChange::RenameDraft(name) => {
                if let Some(draft) = &mut self.draft {
                    draft.step.name = name;
                }
            }
            SessionChange::SetDraftPreview(preview) => {
                if let Some(draft) = &mut self.draft {
                    draft.preview = preview;
                }
            }
            SessionChange::CloseDraft => self.draft = None,
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            SessionChange::EnterSketch(_) => "Enter sketch",
            SessionChange::LeaveSketch => "Leave sketch",
            SessionChange::SetTool(_) => "Set tool",
            SessionChange::ToggleStepVisibility(_) => "Toggle step visibility",
            SessionChange::TogglePartVisibility(_) => "Toggle part visibility",
            SessionChange::SetRollback(_) => "Move rollback bar",
            SessionChange::OpenDraft(_) => "Open step dialog",
            SessionChange::EditDraft(_) => "Edit step dialog",
            SessionChange::CheckpointDraft => "Checkpoint step dialog",
            SessionChange::UndoDraft => "Undo in step dialog",
            SessionChange::RenameDraft(_) => "Rename step dialog",
            SessionChange::SetDraftPreview(_) => "Toggle step preview",
            SessionChange::CloseDraft => "Close step dialog",
        }
        .into()
    }
}

const fn is_placement(edit: &ModelingTransaction) -> bool {
    matches!(
        edit,
        ModelingTransaction::EditInsert {
            change: crate::operation::insert::InsertChange::SetPlacement(_),
            ..
        }
    )
}

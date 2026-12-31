//! A step dialog driven through its tool, on a part in memory and without a UI.

use modeling_module::expression::Expression;
use modeling_module::number::Input;
use modeling_module::operation::sketch::{Sketch, SketchChange};
use modeling_module::operation::sketch_commit::solve_edit;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData, Step};
use modeling_module::session_data::SessionData;
use modeling_module::tool::{StepDialog, StepTool, Writes};
use module::tool::Write;
use module::DataSection;
use uuid::Uuid;

/// A part with a new step open in its dialog.
pub struct Dialog {
    pub part: PersistentData,
    session: SessionData,
    dialog: StepDialog,
}

impl Dialog {
    /// Opens a new step with `operation` at the end of `part`.
    pub fn open(part: &PersistentData, operation: ModelingOperation) -> Self {
        let mut open = Self {
            part: part.clone(),
            session: SessionData::default(),
            dialog: StepDialog::default(),
        };
        let id = Uuid::from_u128(0xd1a);
        let draft = StepTool::new_draft(id, "Step".into(), operation, None, Some(1));
        open.write(StepTool::open(draft));
        open
    }

    fn write(&mut self, writes: Writes) {
        for write in writes {
            match write {
                Write::Persistent(change) => self.part.apply(change),
                Write::Session(change) => self.session.apply(change),
            }
        }
    }

    pub fn tool(&self) -> StepTool<'_> {
        StepTool::new(&self.part, &self.session)
    }

    pub fn operation(&self) -> ModelingOperation {
        let draft = self.tool().draft().expect("the dialog is open");
        draft.item.operation.clone()
    }

    /// Edits the draft as one undo step.
    pub fn edit(&mut self, edit: impl FnOnce(&mut ModelingOperation)) {
        let mut operation = self.operation();
        edit(&mut operation);
        self.write_edits(self.tool().edits(&operation));
    }

    /// Writes `edits` into the draft as one undo step.
    pub fn write_edits(&mut self, edits: Vec<ModelingTransaction>) {
        let writes = StepTool::edit(&mut self.dialog.batch, None, edits, false);
        self.write(writes);
    }

    /// Why Accept waits.
    pub fn refusal(&self) -> Option<String> {
        let refusal = self.tool().refusal(&self.dialog);
        refusal.map(Into::into)
    }

    /// Accepts the step and builds the part, which must build without an error.
    pub fn accept(mut self) -> BuiltModel {
        assert_eq!(self.refusal(), None);
        let writes = self.tool().accept();
        self.write(writes);
        let built = self.part.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        built
    }
}

/// Commits one sketch edit through the draft, checks Undo and returns the edited step.
pub fn sketch_edit(
    sketch: &Sketch,
    changes: Vec<SketchChange>,
    expressions: Vec<(Input, Expression)>,
) -> Step {
    let changes = solve_edit(sketch, None, changes, false).expect("the edit solves");
    let operation = ModelingOperation::Sketch(sketch.clone());
    let mut dialog = Dialog::open(&PersistentData::default(), operation);
    let draft = dialog.session.draft.as_mut().expect("the sketch is open");
    draft.item.expressions = expressions;
    let before = draft.item.clone();
    dialog.write(dialog.tool().edit_sketch(before.id, changes));
    let edited = dialog.tool().draft().unwrap().item.clone();
    let undo = StepTool::undo(&mut dialog.dialog, false);
    dialog.write(undo);
    assert_eq!(dialog.tool().draft().unwrap().item, before);
    edited
}

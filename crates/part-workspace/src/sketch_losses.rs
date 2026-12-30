//! Names in a notice what an edit of a sketch takes along that the user didn't pick:
//! "Deleting Fillet 1 removed Circular pattern 1".

use crate::{Cx, PartWorkspace, ViewCx};
use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::tool::sketch_delete::{delete, removed, Several};
use modeling_workspace::viewport::sketch_mode::SketchPick;
use uuid::Uuid;
use workspace::Read;

impl PartWorkspace {
    /// Says that `what` removed everything `after` lacks of `before` besides `picked`: "Trim removed Distance 12 mm".
    pub(crate) fn name_losses(
        &mut self,
        cx: &Cx<'_>,
        step: Uuid,
        sketches: [&Sketch; 2],
        picked: &[Uuid],
        what: &str,
    ) {
        let name = |id| Self::conflict_name(&cx.read(), step, sketches[0], id);
        if let Some(removed) = removed(sketches, picked, what, name) {
            self.notify(removed);
        }
    }

    /// The sketch a dialog of the open sketch started from, `None` while it changed nothing.
    pub(crate) fn sketch_opened<'v>(cx: &ViewCx<'v>, history: usize) -> Option<&'v Sketch> {
        match &Self::draft(cx)?.history.get(history)?.snapshot.operation {
            ModelingOperation::Sketch(opened) => Some(opened),
            _ => None,
        }
    }

    /// Deletes `picks` and what the glyph `glyph` stands for, naming in a notice what goes with them, which it calls `several` when they are more than one.
    pub(crate) fn delete_from_sketch(
        &mut self,
        cx: &mut Cx<'_>,
        step: Uuid,
        sketch: &Sketch,
        picks: Vec<SketchPick>,
        glyph: Option<Uuid>,
        several: Several,
    ) {
        let refused = glyph.is_some_and(|id| self.refuse_fillet_dimension(sketch, id));
        let deletion = delete(sketch, picks, glyph.filter(|_| !refused), several, |id| {
            Self::conflict_name(&cx.read(), step, sketch, id)
        });
        if let Some(notice) = deletion.notice {
            self.notify(notice);
        }
        if deletion.after != *sketch {
            Self::edit_sketch(cx, step, deletion.changes);
        }
    }
}

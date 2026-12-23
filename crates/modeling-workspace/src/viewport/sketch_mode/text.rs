//! The Text tool: one click places the start of a line for letters to stand on.

use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
};
use modeling_module::operation::sketch_text::{SketchFont, SketchText, TextAlign, TextPlace};

use super::{
    add_point, infer_drawn, materialize, Classified, Cursor, Ids, Proposal, ToolOutput, ToolState,
};

/// How high the capital letters of a new text are.
const HEIGHT: f64 = 10.0;
/// How long the line of a text is before its letters give it their length.
const EMPTY_LENGTH: f64 = 30.0;

/// The proposal of a Text click: a level construction line from the click with an empty text on it.
pub(super) fn draw(
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    let subject = ids.take();
    let shape = [add_point(subject, cursor.pos)];
    let inference = infer_drawn(sketch, &shape, subject, cursor, classified, state, None);
    proposal.pos = inference.pos;
    let start = materialize(sketch, subject, &inference, ids);
    proposal.hints = inference.constraints;
    let (end, line, text) = (ids.take(), ids.take(), ids.take());
    let mut changes = start.changes;
    changes.extend([
        add_point(end, Point2D::new(start.pos.x + EMPTY_LENGTH, start.pos.y)),
        SketchChange::AddEntity {
            id: line,
            entity: SketchEntity::Line {
                start: start.point,
                end,
            },
        },
        SketchChange::SetConstruction {
            id: line,
            construction: true,
        },
        SketchChange::AddConstraint {
            id: ids.take(),
            constraint: SketchConstraint::Horizontal { line },
        },
        SketchChange::AddEntity {
            id: text,
            entity: SketchEntity::Text(Box::new(SketchText {
                on: line,
                content: String::new(),
                font: SketchFont::default(),
                height: HEIGHT,
                align: TextAlign::default(),
                stands: TextPlace::default(),
                mirrored: false,
            })),
        },
    ]);
    proposal.output = ToolOutput {
        committed: true,
        changes,
        inferred: start.inferred,
        finished: true,
    };
}

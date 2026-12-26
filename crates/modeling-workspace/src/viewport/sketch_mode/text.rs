//! The Text tool: one click places the start of a line for letters to stand on, or takes an arc or a curve of free shape for them to follow.

use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
};
use modeling_module::operation::sketch_text::{SketchFont, SketchText, TextAlign, TextPlace};

use modeling_module::operation::text_path::TextPath;

use super::{
    add_point, closest_on_entity, dist2d, infer_drawn, materialize, Classified, Cursor, Ids,
    Proposal, ToolOutput, ToolState, ENTITY_SNAP_PX,
};

/// How high the capital letters of a new text are.
const HEIGHT: f64 = 10.0;
/// How long the line of a text is before its letters give it their length.
const EMPTY_LENGTH: f64 = 30.0;

/// A new empty text on the line or curve `on`.
fn text_on(on: uuid::Uuid) -> SketchText {
    SketchText {
        on,
        content: String::new(),
        font: SketchFont::default(),
        height: HEIGHT,
        align: TextAlign::default(),
        stands: TextPlace::default(),
        mirrored: false,
        turned: false,
    }
}

/// The text a click on an arc, a spline or a copy of free shape places, in the middle of it and reading from left to right where the click is, and the clicked point.
fn along_curve(sketch: &Sketch, cursor: Cursor) -> Option<(SketchText, Point2D)> {
    let reach = ENTITY_SNAP_PX / cursor.px_per_world.max(1e-9);
    let (id, entity, at) = sketch
        .entities
        .iter()
        .filter(|(_, e)| {
            matches!(
                e,
                SketchEntity::Arc { .. } | SketchEntity::Spline { .. } | SketchEntity::Curve(_)
            )
        })
        .filter_map(|(id, e)| Some((*id, e, closest_on_entity(sketch, e, cursor.pos)?)))
        .filter(|(.., at)| dist2d(cursor.pos, *at) <= reach)
        .min_by(|a, b| dist2d(cursor.pos, a.2).total_cmp(&dist2d(cursor.pos, b.2)))?;
    let path = TextPath::of(entity, |point| sketch.point_position(point))?;
    let text = SketchText {
        align: TextAlign::Center,
        turned: path.direction_near(at).0 < -1e-9,
        ..text_on(id)
    };
    Some((text, at))
}

/// The proposal of a Text click: an empty text on the curve under the cursor, else on a level construction line from the click.
pub(super) fn draw(
    state: &ToolState,
    ids: &mut Ids,
    classified: &mut Classified,
    cursor: Cursor,
    sketch: &Sketch,
    proposal: &mut Proposal,
) {
    if let Some((text, at)) = along_curve(sketch, cursor) {
        proposal.pos = at;
        proposal.output = ToolOutput {
            committed: true,
            changes: vec![SketchChange::AddEntity {
                id: ids.take(),
                entity: SketchEntity::Text(Box::new(text)),
            }],
            finished: true,
            ..ToolOutput::default()
        };
        return;
    }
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
            entity: SketchEntity::Text(Box::new(text_on(line))),
        },
    ]);
    proposal.output = ToolOutput {
        committed: true,
        changes,
        inferred: start.inferred,
        finished: true,
        formulas: Vec::new(),
    };
}

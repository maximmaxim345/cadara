//! What the Text dialog of a sketch decides: what it writes, which letters and fonts it can't use
//! and what is missing.

use super::sketch_names::{all_of, element_name, words, SketchPick};
use crate::inputs::ProjectInputs;
use crate::operation::sketch::{Sketch, SketchChange, SketchEntity};
use crate::operation::sketch_text::{
    OwnFont, Sharing, SketchFont, SketchText, TextAlign, TextChange, TextPlace,
};
use crate::operation::text_path::TextPath;
use crate::operation::Operation;
use uuid::Uuid;

/// How high the capital letters of a new text are.
const HEIGHT: f64 = 10.0;

/// A new empty text on `on`: a line, an arc, a spline or a copy of one.
#[must_use]
pub fn new_text(on: Uuid) -> SketchText {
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

/// Where letters on `curve` of `sketch` run, `None` for a curve that carries none.
#[must_use]
pub fn path(sketch: &Sketch, curve: Uuid) -> Option<TextPath> {
    let curve = sketch.entity(curve)?;
    TextPath::of(&curve, |point| sketch.point_position(point))
}

/// "Sans has no letter ☃ (U+2603). It is left out.", `None` when the font has them all. The code tells a character no font of the app draws.
#[must_use]
pub fn missing_letters(text: &SketchText, inputs: &dyn ProjectInputs) -> Option<String> {
    let font = text.font.name();
    let missing: Vec<String> = text
        .missing(inputs)
        .iter()
        .map(|c| format!("{c} (U+{:04X})", u32::from(*c)))
        .collect();
    match missing.as_slice() {
        [] => None,
        [one] => Some(words::sketch_font_lacks_letter(font, one)),
        _ => Some(words::sketch_font_lacks_letters(font, all_of(missing))),
    }
}

/// What a text still lacks, `None` once it can be accepted.
#[must_use]
pub fn missing(text: &SketchText) -> Option<&'static str> {
    let empty = text.content.trim().is_empty();
    empty.then(words::sketch_type_text)
}

/// Checks that a project may carry the font file `bytes`, which it does to everyone who opens it.
///
/// # Errors
///
/// Why the file can't be used.
pub fn check_font(bytes: &[u8]) -> Result<(), String> {
    match OwnFont::read(bytes).map(|font| font.sharing()) {
        Ok(Sharing::Allowed) => Ok(()),
        Ok(Sharing::ViewOnly) => Err(words::sketch_font_view_only().into()),
        Ok(Sharing::Forbidden) => Err(words::sketch_font_forbidden().into()),
        Err(e) => Err(e.to_string()),
    }
}

/// Which texts a delete of `picks` took along with the curves they stand on, from the sketch
/// `before` and `after` it.
#[must_use]
pub fn deleted_texts(before: &Sketch, after: &Sketch, picks: &[SketchPick]) -> Option<String> {
    let taken: Vec<(Uuid, Uuid)> = before
        .entities
        .iter()
        .filter_map(|(id, _)| Some((*id, before.text(*id)?.on)))
        .filter(|(id, _)| {
            after.text(*id).is_none()
                && !picks.contains(&SketchPick::Entity(*id))
                && before.pattern_copy(*id).is_none()
        })
        .collect();
    let straight = taken
        .iter()
        .all(|(_, on)| matches!(before.entity(*on), Some(SketchEntity::Line { .. })));
    let names = taken.iter();
    let names = names.map(|(id, _)| element_name(before, SketchPick::Entity(*id)));
    let names = all_of(names.collect());
    (!taken.is_empty()).then(|| {
        if straight {
            words::sketch_deleted_with_line(&names)
        } else {
            words::sketch_deleted_with_curve(&names)
        }
    })
}

/// What turns `stored` into `wanted`, one change for each field.
#[must_use]
pub fn field_changes(id: Uuid, stored: &SketchText, wanted: &SketchText) -> Vec<SketchChange> {
    [
        (stored.content != wanted.content).then(|| TextChange::Content(wanted.content.clone())),
        (stored.font != wanted.font).then(|| TextChange::Font(wanted.font.clone())),
        (stored.height.to_bits() != wanted.height.to_bits())
            .then_some(TextChange::Height(wanted.height)),
        (stored.align != wanted.align).then_some(TextChange::Align(wanted.align)),
        (stored.stands != wanted.stands).then_some(TextChange::Stands(wanted.stands)),
        (stored.turned != wanted.turned).then_some(TextChange::Turned(wanted.turned)),
    ]
    .into_iter()
    .flatten()
    .map(|change| SketchChange::SetText { entity: id, change })
    .collect()
}

/// The changes a click placed text `id` with, now with `text` on a line as long as its letters.
#[must_use]
pub fn placed_changes(
    sketch: &Sketch,
    placed: &[SketchChange],
    id: Uuid,
    text: &SketchText,
    inputs: &dyn ProjectInputs,
) -> Vec<SketchChange> {
    let mut drawn = sketch.clone();
    for change in placed {
        drawn.apply_change(change.clone());
    }
    let line = match drawn.entity(text.on) {
        Some(SketchEntity::Line { start, end }) => drawn
            .point_position(start)
            .zip(drawn.point_position(end))
            .map(|(from, to)| (end, from, to)),
        _ => None,
    };
    let longer = line.and_then(|(end, from, to)| {
        let placed = text.placed(id, &TextPath::Line(from, to), inputs)?;
        let mut at = from;
        at.x += placed.corners[0]
            .distance(placed.corners[1])
            .max(text.height);
        Some((end, at))
    });
    placed
        .iter()
        .cloned()
        .map(|mut change| {
            match &mut change {
                SketchChange::AddEntity {
                    entity: SketchEntity::Text(new),
                    ..
                } => **new = text.clone(),
                SketchChange::AddPoint { id, point } => {
                    if let Some((_, at)) = longer.filter(|(end, _)| end == id) {
                        point.pos = at;
                    }
                }
                _ => {}
            }
            change
        })
        .collect()
}

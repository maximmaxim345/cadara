//! What an exported file will lack of a model or have otherwise than meant.

use crate::documents::few_list;
use crate::wrongs::{makes_shape, name_in, wrong_with, Doubt, Failure, Hidden, Wrong};
use modeling_module::expression::Units;
use modeling_module::operation::import::{damaged_parts, part_names};
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::step_error::LeftOut;
use project::{DataId, ProjectView};

texts::area!(words, "export");

/// The most lines about it a dialog shows, so it stays on a phone's screen.
pub const SHOWN_GAPS: usize = 3;

/// A Part as its own export writes it.
pub struct OwnPart<'a> {
    pub view: &'a ProjectView,
    pub data: DataId,
    pub steps: &'a PersistentData,
    pub built: &'a BuiltModel,
    pub units: Units,
    /// Whether the file holds whole bodies, not only a flat face.
    pub whole: bool,
}

/// What the file of `part` lacks or may have wrong, a line each.
#[must_use]
pub fn gaps_of_part(part: &OwnPart<'_>) -> Vec<String> {
    let wrongs = wrong_with(part.view, part.data, part.built, Hidden::LeftOut, |_| true);
    let lines = wrongs.into_iter().flat_map(|wrong| match wrong {
        Wrong::Failure(Failure::Step { step, .. }) => failed_step(part, step).into_iter().collect(),
        Wrong::Doubt(Doubt::Steps { steps, .. }) => {
            let names = steps.iter().map(|id| name_in(part.view, part.data, *id));
            let names: Vec<_> = names.collect();
            vec![words::export_steps_doubted(few_list(&names))]
        }
        Wrong::LeftOut(left_out) if part.whole => left_out_lines(&left_out),
        Wrong::LeftOut(_) => Vec::new(),
        // A Part places nothing.
        Wrong::Failure(
            Failure::Instance { .. }
            | Failure::Joint { .. }
            | Failure::Positions { .. }
            | Failure::Link { .. }
            | Failure::Pattern { .. }
            | Failure::Input { .. },
        )
        | Wrong::Doubt(Doubt::Snap { .. } | Doubt::Axis { .. }) => wrong.lines(part.view),
    });
    lines.collect()
}

/// Why `step` fails. A sketch, a datum or an image makes nothing a file holds, and a step that
/// can't do without it fails on its own.
fn failed_step(part: &OwnPart<'_>, step: uuid::Uuid) -> Option<String> {
    let error = part.built.errors.iter().find(|error| error.step == step)?;
    let step = part.steps.steps().iter().find(|other| other.id == step)?;
    makes_shape(step).then(|| words::export_step_fails(&step.name, error.text(part.units)))
}

/// What came in of a file without a part or in another place, a line each.
#[must_use]
pub fn left_out_lines(left_out: &LeftOut) -> Vec<String> {
    let file = &left_out.file;
    let damaged = (!left_out.damaged.is_empty())
        .then(|| words::export_damaged_parts(file, damaged_parts(&left_out.damaged)));
    let misplaced = (!left_out.misplaced.is_empty())
        .then(|| words::export_misplaced_parts(file, part_names(&left_out.misplaced)));
    let elsewhere = (!left_out.other_files.is_empty())
        .then(|| words::export_parts_elsewhere(file, left_out.other_files.join(", ")));
    [damaged, misplaced, elsewhere]
        .into_iter()
        .flatten()
        .collect()
}

/// The first of `lines`, then `more` with how many others there are.
#[must_use]
pub fn first_lines(mut lines: Vec<String>, more: impl Fn(usize) -> String) -> Vec<String> {
    let left = lines.len().saturating_sub(SHOWN_GAPS);
    lines.truncate(SHOWN_GAPS);
    lines.extend((left > 0).then(|| more(left)));
    lines
}

/// The first of `lines` about a Part, then how many more there are.
#[must_use]
pub fn first_gaps(lines: Vec<String>) -> Vec<String> {
    first_lines(lines, words::export_more_gaps)
}

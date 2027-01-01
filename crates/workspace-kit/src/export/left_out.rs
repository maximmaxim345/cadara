//! What an exported file will lack of a model, since a step fails or an imported file was damaged.

use modeling_module::expression::Units;
use modeling_module::operation::import::{damaged_parts, part_names};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use uuid::Uuid;

texts::area!(words, "export");

/// The most lines about it a dialog shows, so it stays on a phone's screen.
pub const SHOWN_GAPS: usize = 3;

/// The steps of `part` that fail in `built`, a line each. A sketch, a datum or an image makes
/// nothing a file holds, and a step that can't do without it fails on its own.
#[must_use]
pub fn failed_steps(part: &PersistentData, built: &BuiltModel, units: Units) -> Vec<String> {
    let lines = built.errors.iter().filter_map(|error| {
        let step = part.steps().iter().find(|step| step.id == error.step)?;
        let makes_none = matches!(
            step.operation,
            ModelingOperation::Sketch(_)
                | ModelingOperation::Datum(_)
                | ModelingOperation::ReferenceImage(_)
        );
        (!makes_none).then(|| words::export_step_fails(&step.name, error.text(units)))
    });
    lines.collect()
}

/// What `model` and those parts it places whose ids `holds` accepts lack of imported files, each
/// line once.
pub fn left_out_of_imports(model: &BuiltModel, holds: impl Fn(Uuid) -> bool) -> Vec<String> {
    let mut lines = Vec::new();
    add_left_out(model, &holds, &mut lines);
    lines
}

fn add_left_out(model: &BuiltModel, holds: &dyn Fn(Uuid) -> bool, lines: &mut Vec<String>) {
    for left_out in &model.left_out {
        let file = &left_out.file;
        let damaged = (!left_out.damaged.is_empty())
            .then(|| words::export_damaged_parts(file, damaged_parts(&left_out.damaged)));
        let misplaced = (!left_out.misplaced.is_empty())
            .then(|| words::export_misplaced_parts(file, part_names(&left_out.misplaced)));
        let elsewhere = (!left_out.other_files.is_empty())
            .then(|| words::export_parts_elsewhere(file, left_out.other_files.join(", ")));
        for line in [damaged, misplaced, elsewhere].into_iter().flatten() {
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
    }
    let placed = model.occurrences.iter().filter(|placed| placed.shown);
    for placed in placed.filter(|placed| holds(placed.id)) {
        add_left_out(&placed.source, &|_| true, lines);
    }
}

/// The first of `lines` about a part, then how many more there are.
#[must_use]
pub fn first_gaps(mut lines: Vec<String>) -> Vec<String> {
    let more = lines.len().saturating_sub(SHOWN_GAPS);
    lines.truncate(SHOWN_GAPS);
    lines.extend((more > 0).then(|| words::export_more_gaps(more)));
    lines
}

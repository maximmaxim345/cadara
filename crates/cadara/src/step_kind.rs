//! Step kinds: what the add buttons create and how each kind shows.

use modeling_module::operation::ModelingOperation;

/// Step kinds offered by the add buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    Sketch,
    Extrude,
    Fillet,
    Chamfer,
    Datum,
    Hole,
    Shell,
    Revolve,
    Sweep,
    Loft,
    Pattern,
    Insert,
    Joint,
    Move,
    Image,
    Import,
}

/// Step kind of an operation, for glyphs and per-kind tree controls.
pub const fn step_kind(operation: &ModelingOperation) -> StepKind {
    match operation {
        ModelingOperation::Sketch(_) => StepKind::Sketch,
        ModelingOperation::Extrude(_) => StepKind::Extrude,
        ModelingOperation::Fillet(_) => StepKind::Fillet,
        ModelingOperation::Chamfer(_) => StepKind::Chamfer,
        ModelingOperation::Hole(_) => StepKind::Hole,
        ModelingOperation::Datum(_) => StepKind::Datum,
        ModelingOperation::Shell(_) => StepKind::Shell,
        ModelingOperation::Revolve(_) => StepKind::Revolve,
        ModelingOperation::Sweep(_) => StepKind::Sweep,
        ModelingOperation::Loft(_) => StepKind::Loft,
        ModelingOperation::Pattern(_) => StepKind::Pattern,
        ModelingOperation::Insert(_) => StepKind::Insert,
        ModelingOperation::Joint(_) => StepKind::Joint,
        ModelingOperation::Move(_) => StepKind::Move,
        ModelingOperation::ReferenceImage(_) => StepKind::Image,
        ModelingOperation::Import(_) => StepKind::Import,
    }
}

/// Placeholder glyph of a step kind, shown above toolbar labels and in
/// the design tree.
pub const fn step_glyph(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Sketch => "\u{270e}",
        StepKind::Extrude => "\u{21a5}",
        StepKind::Revolve => "\u{21bb}",
        StepKind::Sweep => "\u{21dd}",
        StepKind::Loft => "\u{224b}",
        StepKind::Fillet => "\u{25dc}",
        StepKind::Chamfer => "\u{25e3}",
        StepKind::Hole => "\u{25c9}",
        StepKind::Shell => "\u{25a3}",
        StepKind::Pattern => "\u{25a6}",
        StepKind::Datum => "\u{25b1}",
        StepKind::Insert => "\u{2750}",
        StepKind::Joint => "\u{25ce}",
        StepKind::Move => "\u{2725}",
        StepKind::Image => "\u{25a8}",
        StepKind::Import => "\u{21e9}",
    }
}

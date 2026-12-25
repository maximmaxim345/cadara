//! Step kinds: what the add buttons create and how each kind shows.

use icara::Icon;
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
    Thread,
    Shell,
    Lid,
    Combine,
    Revolve,
    Sweep,
    Loft,
    Coil,
    Gear,
    Pattern,
    Move,
    Image,
    Import,
    Rib,
    Draft,
    DeleteFace,
    OffsetFace,
    Thicken,
    ContourFlange,
    Flange,
    ConvertToSheet,
    Split,
    Scale,
}

/// Step kind of an operation, for icons and per-kind tree controls.
pub const fn step_kind(operation: &ModelingOperation) -> StepKind {
    match operation {
        ModelingOperation::Sketch(_) => StepKind::Sketch,
        ModelingOperation::Extrude(_) => StepKind::Extrude,
        ModelingOperation::Fillet(_) => StepKind::Fillet,
        ModelingOperation::Chamfer(_) => StepKind::Chamfer,
        ModelingOperation::Hole(_) => StepKind::Hole,
        ModelingOperation::Thread(_) => StepKind::Thread,
        ModelingOperation::Datum(_) => StepKind::Datum,
        ModelingOperation::Shell(_) => StepKind::Shell,
        ModelingOperation::Lid(_) => StepKind::Lid,
        ModelingOperation::Revolve(_) => StepKind::Revolve,
        ModelingOperation::Sweep(_) => StepKind::Sweep,
        ModelingOperation::Loft(_) => StepKind::Loft,
        ModelingOperation::Pattern(_) => StepKind::Pattern,
        ModelingOperation::Move(_) => StepKind::Move,
        ModelingOperation::ReferenceImage(_) => StepKind::Image,
        ModelingOperation::Import(_) => StepKind::Import,
        ModelingOperation::Combine(_) => StepKind::Combine,
        ModelingOperation::Coil(_) => StepKind::Coil,
        ModelingOperation::Split(_) => StepKind::Split,
        ModelingOperation::Gear(_) => StepKind::Gear,
        ModelingOperation::Rib(_) => StepKind::Rib,
        ModelingOperation::Draft(_) => StepKind::Draft,
        ModelingOperation::DeleteFace(_) => StepKind::DeleteFace,
        ModelingOperation::OffsetFace(_) => StepKind::OffsetFace,
        ModelingOperation::Thicken(_) => StepKind::Thicken,
        ModelingOperation::ContourFlange(_) => StepKind::ContourFlange,
        ModelingOperation::Flange(_) => StepKind::Flange,
        ModelingOperation::ConvertToSheet(_) => StepKind::ConvertToSheet,
        ModelingOperation::Scale(_) => StepKind::Scale,
    }
}

/// Icon of a step kind, shown above toolbar labels and in the design tree.
pub const fn step_icon(kind: StepKind) -> Icon {
    match kind {
        StepKind::Sketch => Icon::Sketch,
        StepKind::Extrude => Icon::Extrude,
        StepKind::Revolve => Icon::Revolve,
        StepKind::Sweep => Icon::Sweep,
        StepKind::Loft => Icon::Loft,
        StepKind::Coil => Icon::Coil,
        StepKind::Gear => Icon::Gear,
        StepKind::Fillet => Icon::Fillet,
        StepKind::Chamfer => Icon::Chamfer,
        StepKind::Hole => Icon::Hole,
        StepKind::Thread => Icon::Thread,
        StepKind::Shell => Icon::Shell,
        StepKind::Lid => Icon::Lid,
        StepKind::Combine => Icon::Combine,
        StepKind::Pattern => Icon::Pattern,
        StepKind::Datum => Icon::Datum,
        StepKind::Move => Icon::Move,
        StepKind::Image => Icon::Image,
        StepKind::Import => Icon::Import,
        StepKind::Split => Icon::Split,
        StepKind::Rib => Icon::Rib,
        StepKind::Draft => Icon::DraftFaces,
        StepKind::DeleteFace => Icon::DeleteFace,
        StepKind::OffsetFace => Icon::OffsetFace,
        StepKind::Thicken => Icon::Thicken,
        StepKind::ContourFlange => Icon::ContourFlange,
        StepKind::Flange => Icon::Flange,
        StepKind::ConvertToSheet => Icon::ConvertToSheet,
        StepKind::Scale => Icon::Scale,
    }
}

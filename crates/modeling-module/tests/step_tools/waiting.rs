//! What every new step asks for, before anything of it is picked.

use super::common::dialog::Dialog;
use super::common::fillets::cube;
use modeling_module::operation::chamfer::Chamfer;
use modeling_module::operation::coil::{Coil, CoilSection};
use modeling_module::operation::combine::Combine;
use modeling_module::operation::contour_flange::ContourFlange;
use modeling_module::operation::convert_to_sheet::ConvertToSheet;
use modeling_module::operation::datum::DatumPlane;
use modeling_module::operation::delete_face::DeleteFace;
use modeling_module::operation::draft::DraftFaces;
use modeling_module::operation::extrude::{Extrude, RegionSelection};
use modeling_module::operation::fillet::Fillet;
use modeling_module::operation::flange::Flange;
use modeling_module::operation::gear::Gear;
use modeling_module::operation::hole::Hole;
use modeling_module::operation::lid::Lid;
use modeling_module::operation::loft::Loft;
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::move_face::{MoveFace, MoveFaceKind};
use modeling_module::operation::offset_face::OffsetFace;
use modeling_module::operation::pattern::PatternSource;
use modeling_module::operation::revolve::Revolve;
use modeling_module::operation::rib::Rib;
use modeling_module::operation::scale::{Scale, ScaleCenter};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::split::Split;
use modeling_module::operation::sweep::{RoundProfile, Sweep, SweepGuide};
use modeling_module::operation::thicken::Thicken;
use modeling_module::operation::thread_step::ThreadStep;
use modeling_module::operation::ModelingOperation as Op;
use modeling_module::tool::datum::DatumType;
use modeling_module::tool::inputs::StepInput;
use modeling_module::tool::pattern::{self, PatternInput};
use modeling_module::tool::sweep::SweepInput;

const NONE: RegionSelection = RegionSelection::Regions(Vec::new());

/// Every kind with nothing picked, with how many inputs it has and what it asks for first.
pub fn new_steps() -> Vec<(Op, usize, Option<&'static str>)> {
    let extrude = Extrude {
        regions: NONE,
        ..Extrude::default()
    };
    let revolve = Revolve {
        regions: NONE,
        ..Revolve::default()
    };
    let aligned = MoveBody {
        align: Some(Box::default()),
        ..MoveBody::default()
    };
    let sketched = Coil {
        section: CoilSection::Sketch,
        ..Coil::default()
    };
    let swept = Sweep {
        regions: NONE,
        ..Sweep::default()
    };
    let guided = Sweep {
        guide: Some(SweepGuide::default()),
        ..swept.clone()
    };
    let round = Sweep {
        round: Some(RoundProfile::default()),
        ..swept.clone()
    };
    let from_vertex = Scale {
        center: ScaleCenter::Vertex(None),
        ..Scale::default()
    };
    let turned = MoveFace {
        kind: MoveFaceKind::Turn,
        ..MoveFace::default()
    };
    let bodies = PatternSource::Bodies {
        bodies: Vec::new(),
        new_body: false,
    };
    let edges = "Pick the edges to round, or faces for all their edges.";
    let sections =
        "Pick at least two sections: a region per sketch, or a sketch's Point at either end.";
    let from = "Pick a face or round edge of the body to move.";
    let regions = "Pick the regions to sweep.";
    vec![
        (
            Op::Extrude(extrude),
            1,
            Some("Pick the regions or faces to extrude."),
        ),
        (
            Op::Revolve(revolve),
            2,
            Some("Pick the regions to revolve."),
        ),
        (Op::Fillet(Fillet::default()), 1, Some(edges)),
        (
            Op::Chamfer(Chamfer::default()),
            1,
            Some("Pick the edges to chamfer, or faces for all their edges."),
        ),
        (
            Op::Shell(Shell::default()),
            1,
            Some("Pick the faces to leave open."),
        ),
        (
            Op::Hole(Hole::default()),
            2,
            Some("Pick a flat face, a cylinder or sketch points for the hole."),
        ),
        (
            Op::Pattern(pattern::circular(PatternSource::default())),
            2,
            Some("Pick a face of each step to copy."),
        ),
        (
            Op::Pattern(pattern::mirrored(bodies)),
            2,
            Some("Pick the bodies to copy."),
        ),
        (Op::Sweep(swept), 2, Some(regions)),
        (Op::Sweep(guided), 3, Some(regions)),
        (Op::Sweep(round), 1, Some("Pick the path to sweep along.")),
        (Op::Loft(Loft::new()), 2, Some(sections)),
        (
            Op::Combine(Combine::default()),
            2,
            Some("Pick the body to keep."),
        ),
        (
            Op::Move(MoveBody::default()),
            1,
            Some("Pick a face of the body to move."),
        ),
        (Op::Move(aligned), 3, Some(from)),
        (
            Op::Scale(Scale::default()),
            1,
            Some("Pick the bodies to scale."),
        ),
        (Op::Scale(from_vertex), 2, Some("Pick the bodies to scale.")),
        (
            Op::Split(Split::default()),
            2,
            Some("Pick the bodies to split."),
        ),
        (
            Op::Draft(DraftFaces::default()),
            2,
            Some("Pick the faces to tilt."),
        ),
        (
            Op::Rib(Rib::default()),
            1,
            Some("Pick a sketch curve for the rib."),
        ),
        (
            Op::Coil(Coil::default()),
            1,
            Some("Pick the axis for the coil."),
        ),
        (Op::Coil(sketched), 2, Some("Pick the axis for the coil.")),
        (Op::Gear(Gear::default()), 1, None),
        (
            Op::Thread(ThreadStep::default()),
            1,
            Some("Pick the side of a rod or the wall of a hole."),
        ),
        (
            Op::Lid(Lid::default()),
            1,
            Some("Pick the flat rim around an opening."),
        ),
        (
            Op::Thicken(Thicken::default()),
            1,
            Some("Pick the faces to thicken."),
        ),
        (
            Op::OffsetFace(OffsetFace::default()),
            1,
            Some("Pick the faces to push in or pull out."),
        ),
        (
            Op::MoveFace(MoveFace::default()),
            2,
            Some("Pick the faces to move."),
        ),
        (Op::MoveFace(turned), 2, Some("Pick the faces to move.")),
        (
            Op::DeleteFace(DeleteFace::default()),
            1,
            Some("Pick the faces to delete."),
        ),
        (
            Op::Flange(Flange::default()),
            1,
            Some("Pick the edges of the sheet to bend flanges up at."),
        ),
        (
            Op::ContourFlange(ContourFlange::default()),
            1,
            Some("Pick a sketch curve for the sheet."),
        ),
        (
            Op::ConvertToSheet(ConvertToSheet::default()),
            2,
            Some("Pick the face that stays in place. The edges to bend come from it."),
        ),
        (Op::Datum(DatumPlane::default()), 1, None),
        (
            Op::Datum(DatumPlane {
                kind: DatumType::Midway.start(),
                ..DatumPlane::default()
            }),
            2,
            Some("Pick the second plane."),
        ),
    ]
}

#[test]
fn accept_says_the_first_pick_every_new_step_waits_for() {
    let part = cube();
    for (operation, count, waits) in new_steps() {
        let inputs = StepInput::of(&operation, false);
        assert_eq!(inputs.len(), count, "{operation:?}");
        for input in inputs {
            assert_ne!(input.hint(&operation), "", "{input:?}");
        }
        let dialog = Dialog::open(&part, operation.clone());
        assert_eq!(dialog.refusal().as_deref(), waits, "{operation:?}");
    }
}

#[test]
fn clearing_an_input_that_holds_nothing_changes_nothing() {
    for (operation, ..) in new_steps() {
        for input in StepInput::of(&operation, false) {
            let restarts = matches!(
                input,
                StepInput::Pattern(PatternInput::Axis | PatternInput::Plane)
                    | StepInput::Sweep(SweepInput::Path)
            );
            let mut cleared = operation.clone();
            input.clear(&mut cleared);
            if !restarts {
                assert_eq!(cleared, operation, "{input:?}");
            }
            assert_eq!(
                StepInput::of(&cleared, false),
                StepInput::of(&operation, false)
            );
        }
    }
}

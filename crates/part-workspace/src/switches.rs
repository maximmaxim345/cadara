//! The buttons and checkboxes of a dialog that set one switch of its step.

use crate::params::DraftMessage;
use crate::selection::{axis_of, sets_direction, PickField};
use crate::{Cx, PartWorkspace, ViewCx};
use modeling_module::operation::pattern::PatternSource;
use modeling_module::operation::ModelingOperation as Op;
use modeling_module::tool::chamfer::ChamferSwitch;
use modeling_module::tool::coil::CoilSwitch;
use modeling_module::tool::combine::CombineSwitch;
use modeling_module::tool::contour_flange::ContourFlangeSwitch;
use modeling_module::tool::datum::{flips, DatumSwitch};
use modeling_module::tool::draft::DraftSwitch;
use modeling_module::tool::flange::FlangeSwitch;
use modeling_module::tool::gear::GearSwitch;
use modeling_module::tool::hole::HoleSwitch;
use modeling_module::tool::inputs::StepSwitch;
use modeling_module::tool::lid::LidSwitch;
use modeling_module::tool::loft::LoftSwitch;
use modeling_module::tool::move_body::MoveSwitch;
use modeling_module::tool::move_face::MoveFaceSwitch;
use modeling_module::tool::pattern::PatternSwitch;
use modeling_module::tool::revolve::RevolveSwitch;
use modeling_module::tool::rib::RibSwitch;
use modeling_module::tool::sweep::SweepSwitch;
use modeling_module::tool::thicken::ThickenSwitch;
use workspace::Read;

impl PartWorkspace {
    /// Sets the switch of the open draft that `message` stands for.
    pub(crate) fn switch(&mut self, cx: &mut Cx<'_>, message: &DraftMessage) {
        let Some(switch) = Self::switch_of(&cx.read(), message) else {
            return;
        };
        let directed = Self::draft(&cx.read())
            .is_some_and(|draft| sets_direction(PickField::Axis, &draft.item.operation));
        self.direction_set[0] |= directed && matches!(message, DraftMessage::FlipAxis);
        self.direction_set[1] |= matches!(message, DraftMessage::FlipSecondAxis);
        self.edit_draft(cx, |op| switch.set(op));
        // Those that show other numbers.
        if matches!(
            message,
            DraftMessage::SetRevolveExtent(_)
                | DraftMessage::SetCoilSize(_)
                | DraftMessage::SetGearType(_)
                | DraftMessage::SetHoleAngledTip(_)
                | DraftMessage::FlipHole
                | DraftMessage::ToggleSnapFit
                | DraftMessage::SetLoftTangent(..)
        ) {
            self.load_numbers();
        }
    }

    /// The switch `message` stands for in the open draft, `None` for a step without it. A button that
    /// turns something over gives the other value than the draft has.
    fn switch_of(cx: &ViewCx<'_>, message: &DraftMessage) -> Option<StepSwitch> {
        let operation = &Self::draft(cx)?.item.operation;
        Some(match (message, operation) {
            (DraftMessage::FlipAxis, _) => {
                let flipped = !axis_of(operation)?.flip;
                match operation {
                    Op::Revolve(_) => StepSwitch::Revolve(RevolveSwitch::Flipped(flipped)),
                    Op::Coil(_) => StepSwitch::Coil(CoilSwitch::Flipped(flipped)),
                    Op::Datum(_) => StepSwitch::Datum(DatumSwitch::AxisFlipped(flipped)),
                    Op::MoveFace(_) => StepSwitch::MoveFace(MoveFaceSwitch::Flipped(flipped)),
                    Op::Pattern(_) => StepSwitch::Pattern(PatternSwitch::Flipped(flipped)),
                    _ => return None,
                }
            }
            (DraftMessage::SetRevolveExtent(kind), _) => {
                StepSwitch::Revolve(RevolveSwitch::Extent(*kind))
            }
            (DraftMessage::FlipChamfer, Op::Chamfer(chamfer)) => {
                let flipped = !chamfer.uneven.as_ref()?.flip;
                StepSwitch::Chamfer(ChamferSwitch::Flipped(flipped))
            }
            (DraftMessage::SetHoleAngledTip(angled), _) => {
                StepSwitch::Hole(HoleSwitch::Tip(Self::tool(cx).hole_tip(*angled)))
            }
            (DraftMessage::FlipHole, Op::Hole(hole)) => {
                StepSwitch::Hole(HoleSwitch::Flipped(!hole.drill.as_ref()?.flipped))
            }
            (DraftMessage::FlipSecondAxis, Op::Pattern(pattern)) => {
                let flipped = !pattern.second()?.direction.flip;
                StepSwitch::Pattern(PatternSwitch::SecondFlipped(flipped))
            }
            (DraftMessage::TogglePatternNewBody, Op::Pattern(pattern)) => match pattern.source() {
                PatternSource::Bodies { new_body, .. } => {
                    StepSwitch::Pattern(PatternSwitch::NewBody(!new_body))
                }
                PatternSource::Features(_) => return None,
            },
            (DraftMessage::SetSweepOrientation(orientation), _) => {
                StepSwitch::Sweep(SweepSwitch::Orientation(*orientation))
            }
            (DraftMessage::ToggleSweepChain, Op::Sweep(sweep)) => {
                StepSwitch::Sweep(SweepSwitch::Chain(!sweep.chain))
            }
            (DraftMessage::SetSweepGuided(guided), _) => {
                StepSwitch::Sweep(SweepSwitch::Guided(*guided))
            }
            (DraftMessage::SetGuideScale(scales), _) => {
                StepSwitch::Sweep(SweepSwitch::GuideScales(*scales))
            }
            (DraftMessage::FlipSweep, Op::Sweep(sweep)) => {
                StepSwitch::Sweep(SweepSwitch::Flipped(!sweep.part?.flipped))
            }
            (DraftMessage::ToggleLoftClosed, Op::Loft(loft)) => {
                StepSwitch::Loft(LoftSwitch::Closed(!loft.closed))
            }
            (DraftMessage::SetLoftTangent(side, tangent), _) => {
                StepSwitch::Loft(LoftSwitch::Tangent(*side, *tangent))
            }
            (DraftMessage::SetCombineMode(mode), _) => {
                StepSwitch::Combine(CombineSwitch::Mode(*mode))
            }
            (DraftMessage::ToggleKeepTools, Op::Combine(combine)) => {
                StepSwitch::Combine(CombineSwitch::KeepTools(!combine.keep_tools))
            }
            (DraftMessage::FlipAlign, Op::Move(moved)) => {
                StepSwitch::Move(MoveSwitch::Flipped(!moved.align.as_ref()?.flip))
            }
            (DraftMessage::FlipPull, Op::Draft(draft)) => {
                StepSwitch::Draft(DraftSwitch::Flipped(!draft.flipped))
            }
            (DraftMessage::FlipRib, Op::Rib(rib)) => {
                StepSwitch::Rib(RibSwitch::Flipped(!rib.flipped))
            }
            (DraftMessage::SetRibSide(side), _) => StepSwitch::Rib(RibSwitch::Side(*side)),
            (DraftMessage::SetCoilSize(kind), _) => StepSwitch::Coil(CoilSwitch::SizeBy(*kind)),
            (DraftMessage::SetGearType(kind), _) => StepSwitch::Gear(GearSwitch::Type(*kind)),
            (DraftMessage::ToggleSnapFit, Op::Lid(lid)) => {
                StepSwitch::Lid(LidSwitch::Snap(!lid.snap))
            }
            (DraftMessage::SetThickenInside(inside), _) => {
                StepSwitch::Thicken(ThickenSwitch::Inside(*inside))
            }
            (DraftMessage::SetFlangePosition(position), _) => {
                StepSwitch::Flange(FlangeSwitch::Position(*position))
            }
            (DraftMessage::SetRelief(relief), _) => {
                StepSwitch::Flange(FlangeSwitch::Relief(*relief))
            }
            (DraftMessage::FlipSheet, Op::ContourFlange(flange)) => {
                StepSwitch::ContourFlange(ContourFlangeSwitch::LiesRight(!flange.lies_right()))
            }
            (DraftMessage::SetWidthSide(side), _) => {
                StepSwitch::ContourFlange(ContourFlangeSwitch::Side(*side))
            }
            (DraftMessage::FlipDatum, Op::Datum(datum)) => {
                StepSwitch::Datum(DatumSwitch::Flipped(!flips(&datum.kind)?))
            }
            _ => return None,
        })
    }
}

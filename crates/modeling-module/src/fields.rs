//! The fields the transactions of a part set, which two writers who had not seen each other's
//! edits can set to different values (`docs/specs/history-semantics.md` section 6).
//!
//! A number is one field however it was typed: `{"step": .., "input": ..}` holds a plain number,
//! the expression it was typed as, or null where a writer dropped its expression and kept the
//! stored number. What a change sets beside its numbers, such as the kind of an extent, is
//! another field, `{"step": .., "field": "Extrude.SetExtent"}`. The sides of a polygon and the
//! radius of a circle in a sketch, the way a dimension runs or the font of a text are
//! `{"step": .., "sketch": .., "field": "sides"}`, the edges of
//! a further set of a fillet `{"step": .., "set": .., "field": "Fillet.SetEdgesOf"}`.
//!
//! The matches that find the numbers and the fields name every change, so that a new kind of
//! step does not compile before it says which numbers it sets. The label and the text of its
//! fields go to `describe.rs`.

use crate::body::BodyId;
use crate::expression::{Expression, Parameter, Units};
use crate::history_hooks::{in_sketch, read, uuid_at};
use crate::number::{Input, Number};
use crate::operation::{
    chamfer::{ChamferChange, SecondSize},
    coil::{CoilChange, CoilSize},
    combine::CombineChange,
    contour_flange::ContourFlangeChange,
    convert_to_sheet::ConvertToSheetChange,
    datum::{DatumChange, DatumKind},
    delete_face::DeleteFaceChange,
    draft::DraftFacesChange,
    extrude::{ExtrudeChange, ExtrudeExtent},
    fillet::FilletChange,
    flange::FlangeChange,
    gear::GearChange,
    hole::{HoleChange, HoleKind, HoleTip},
    lid::LidChange,
    loft::{LoftChange, LoftEnd},
    move_body::MoveBodyChange,
    move_face::MoveFaceChange,
    offset_face::OffsetFaceChange,
    pattern::{Pattern, PatternChange},
    reference_image::ReferenceImageChange,
    revolve::{RevolveChange, RevolveExtent},
    rib::RibChange,
    scale::ScaleChange,
    shell::ShellChange,
    sketch::{SketchChange, SketchConstraint, SketchEntity, SketchPlane},
    sketch_pattern::PatternValue,
    sketch_polygon::SketchPolygon,
    sketch_text::TextChange,
    split::SplitChange,
    sweep::{PartLength, SweepChange},
    thicken::ThickenChange,
    thread_step::{ThreadChange, ThreadLength},
    ModelingChange, ModelingOperation, Operation,
};
use crate::persistent_data::{
    BodyEntry, ClearBody, ModelingTransaction, PersistentData, Rename, SetBodyMaterial, Step,
};
use crate::ModelingModule;
use project::{ChangeBuilder, DataId, FieldWrite, FieldWrites, ProjectView};
use serde_json::{json, Value};
use uuid::Uuid;

/// Plans giving every body entry naming `material` no material in every Part of `view`.
///
/// Entries of bodies not in the model now are cleared too, as deleting the material does in the
/// same change. Returns the Parts it changes, which the Delete names before it asks.
pub fn plan_clear_material(
    view: &ProjectView,
    material: Uuid,
    cb: &mut ChangeBuilder,
) -> Vec<DataId> {
    let mut cleared = Vec::new();
    for part in view.open_data_by_type::<ModelingModule>() {
        let changes = part.persistent.clear_material(material);
        if changes.is_empty() {
            continue;
        }
        for change in changes {
            part.apply_persistent(change, cb);
        }
        cleared.push(part.id);
    }
    cleared.sort();
    cleared
}

/// The target of the material of the body stored under `id`, `["body_material", <id>]`.
#[must_use]
pub fn body_material_target(id: &BodyId) -> Value {
    json!(["body_material", id])
}

/// The body whose material `target` names.
pub(crate) fn body_of_target(target: &Value) -> Option<BodyId> {
    body_at(target, "body_material")
}

/// What a write of [`body_material_target`] stores that drops the entry of the body, which is
/// neither a material nor `null`, no material on purpose.
const CLEARED: &str = "cleared";

/// The target of how the body stored under `id` is laid flat, `["flat_pattern", <id>]`.
fn flat_pattern_target(id: &BodyId) -> Value {
    json!(["flat_pattern", id])
}

/// The body whose flat pattern `target` names.
pub(crate) fn flat_body_of_target(target: &Value) -> Option<BodyId> {
    body_at(target, "flat_pattern")
}

fn body_at(target: &Value, of: &str) -> Option<BodyId> {
    let [kind, id] = target.as_array()?.as_slice() else {
        return None;
    };
    (kind.as_str()? == of)
        .then(|| serde_json::from_value(id.clone()).ok())
        .flatten()
}

/// How far apart two solves leave one radius at most, in millimeters.
const SAME_RADIUS: f64 = 1e-6;

/// The name of the field `change` sets, `None` for a change that sets no single field.
fn field_name(change: &ModelingChange) -> Option<String> {
    let Value::Object(kind) = serde_json::to_value(change).ok()? else {
        return None;
    };
    let (kind, inner) = kind.into_iter().next()?;
    let field = match inner {
        Value::Object(inner) => inner.into_iter().next()?.0,
        Value::String(field) => field,
        _ => return None,
    };
    Some(format!("{kind}.{field}"))
}

/// The further set of a fillet `change` sets a field of.
const fn set_of(change: &ModelingChange) -> Option<Uuid> {
    match change {
        ModelingChange::Fillet(FilletChange::SetEdgesOf { set, .. }) => Some(*set),
        ModelingChange::Fillet(FilletChange::SetEnd { set, .. }) => *set,
        _ => None,
    }
}

/// The change that sets `field` of `operation` to what it holds, told from `written`, a change
/// that sets it to any value.
fn setting(operation: &ModelingOperation, field: &str, written: &Value) -> Option<Value> {
    let kind = serde_json::to_value(operation).ok()?;
    let change: ModelingChange = read(written)?;
    if kind.as_object()?.keys().next()? != field.split('.').next()? {
        return None;
    }
    let set = set_of(&change);
    if let (Some(set), ModelingOperation::Fillet(fillet)) = (set, operation) {
        fillet.set(set)?;
    }
    let mut changed = operation.clone();
    changed.apply_change(change);
    let back = changed
        .changes_to(operation)
        .into_iter()
        .find(|change| field_name(change).as_deref() == Some(field) && set_of(change) == set);
    back.map_or_else(
        || Some(written.clone()),
        |change| serde_json::to_value(change).ok(),
    )
}

/// The field `name` of the step `step`, or of the further set `set` of a fillet.
fn setting_of(step: &Uuid, name: &str, set: Option<Uuid>) -> Value {
    let mut target = json!({ "step": step, "field": name });
    if let Some(set) = set {
        target["set"] = json!(set);
    }
    target
}

/// The field that says whether a chamfer has a second size, and of which kind.
const CHAMFER_TYPE: &str = texts::untranslated("Chamfer.SetUneven");
/// The field that says whether the radius of a set of edges changes along them.
const FILLET_END: &str = texts::untranslated("Fillet.SetEnd");

/// Whether `value` of [`CHAMFER_TYPE`] or [`FILLET_END`] has the part, null for a change of it.
fn has_part(value: &Value) -> bool {
    value.is_null()
        || matches!(
            read(value),
            Some(
                ModelingChange::Chamfer(ChamferChange::SetUneven(Some(_)))
                    | ModelingChange::Fillet(FilletChange::SetEnd { end: Some(_), .. })
            )
        )
}

/// The numbers `change` sets.
fn numbers_of(change: &ModelingChange) -> Vec<Input> {
    let mut numbers = Vec::new();
    each_number(&mut change.clone(), &mut |number, _| {
        numbers.push(named(Input::Number(number)));
    });
    numbers
}

/// Reads or changes one number of a change, as its field shows it.
type Visit<'f> = &'f mut dyn FnMut(Number, &mut f64);

/// Calls `f` with an angle in degrees.
fn degrees(number: Number, radians: &mut f64, f: Visit) {
    let was = radians.to_degrees();
    let mut shown = was;
    f(number, &mut shown);
    if shown.to_bits() != was.to_bits() {
        *radians = shown.to_radians();
    }
}

/// Calls `f` with each number `change` sets as its field shows it, writing back what `f` makes
/// of it.
#[allow(clippy::too_many_lines, reason = "one match names every change")]
fn each_number(change: &mut ModelingChange, f: Visit) {
    fn count(number: Number, count: &mut u32, f: Visit) {
        let mut shown = f64::from(*count);
        f(number, &mut shown);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            *count = shown as u32;
        }
    }
    match change {
        ModelingChange::Extrude(ExtrudeChange::SetExtent(
            ExtrudeExtent::Blind { depth } | ExtrudeExtent::Symmetric { depth },
        )) => f(Number::Depth, depth),
        ModelingChange::Extrude(ExtrudeChange::SetTaper(taper)) => {
            degrees(Number::Taper, taper, f);
        }
        ModelingChange::Fillet(FilletChange::SetRadius(radius)) => f(Number::Radius, radius),
        ModelingChange::Fillet(FilletChange::SetRadiusOf { set, radius }) => {
            f(Number::RadiusOf(*set), radius);
        }
        ModelingChange::Fillet(FilletChange::SetEndRadius { set, radius }) => {
            f(set.map_or(Number::EndRadius, Number::EndRadiusOf), radius);
        }
        ModelingChange::Fillet(FilletChange::SetEnd {
            set,
            end: Some(end),
        }) => f(
            set.map_or(Number::EndRadius, Number::EndRadiusOf),
            &mut end.radius,
        ),
        ModelingChange::Chamfer(ChamferChange::SetDistance(distance)) => {
            f(Number::Distance, distance);
        }
        ModelingChange::Chamfer(ChamferChange::SetSecondSize(size)) => second_size(size, f),
        ModelingChange::Chamfer(ChamferChange::SetUneven(Some(uneven))) => {
            second_size(&mut uneven.size, f);
        }
        ModelingChange::Datum(DatumChange::SetOffset(offset)) => f(Number::Offset, offset),
        ModelingChange::Datum(DatumChange::SetKind(kind)) => {
            if let DatumKind::Angle { angle, .. } | DatumKind::Tangent { angle, .. } = &mut **kind {
                degrees(Number::DatumAngle, angle, f);
            }
        }
        ModelingChange::Hole(change) => hole_numbers(change, f),
        ModelingChange::Shell(ShellChange::SetThickness(thickness))
        | ModelingChange::Thicken(ThickenChange::SetThickness(thickness)) => {
            let mut shown = thickness.abs();
            f(Number::Thickness, &mut shown);
            *thickness = shown.copysign(*thickness);
        }
        ModelingChange::Revolve(RevolveChange::SetAngle(angle)) => degrees(Number::Angle, angle, f),
        ModelingChange::Revolve(RevolveChange::SetExtent(RevolveExtent::TwoSides {
            second_angle,
        })) => degrees(Number::SecondAngle, second_angle, f),
        ModelingChange::Sweep(SweepChange::SetTwist(twist)) => degrees(Number::Twist, twist, f),
        ModelingChange::Sweep(SweepChange::SetTaper(taper)) => degrees(Number::Taper, taper, f),
        ModelingChange::Sweep(SweepChange::SetRound(Some(round))) => {
            f(Number::Diameter, &mut round.diameter);
            if let Some(wall) = &mut round.wall {
                f(Number::Thickness, wall);
            }
        }
        ModelingChange::Pattern(PatternChange::Set(pattern)) => match pattern {
            Pattern::Linear {
                count: n,
                spacing,
                second,
                ..
            } => {
                count(Number::Count, n, f);
                f(Number::Spacing, spacing);
                if let Some(second) = second {
                    count(Number::SecondCount, &mut second.count, f);
                    f(Number::SecondSpacing, &mut second.spacing);
                }
            }
            Pattern::Circular {
                count: n, angle, ..
            } => {
                count(Number::Count, n, f);
                degrees(Number::Angle, angle, f);
            }
            Pattern::Mirror { .. } => {}
        },
        ModelingChange::Move(change) => move_numbers(change, f),
        ModelingChange::ReferenceImage(change) => image_numbers(change, f),
        ModelingChange::Rib(RibChange::SetThickness(thickness)) => f(Number::Thickness, thickness),
        ModelingChange::OffsetFace(OffsetFaceChange::SetOffset(offset)) => {
            f(Number::Offset, offset);
        }
        ModelingChange::Draft(DraftFacesChange::SetAngle(angle)) => {
            degrees(Number::DraftAngle, angle, f);
        }
        ModelingChange::Coil(change) => match change {
            CoilChange::SetDiameter(diameter) => f(Number::Diameter, diameter),
            CoilChange::SetRevolutions(revolutions) => f(Number::Revolutions, revolutions),
            CoilChange::SetSectionSize(size) => f(Number::SectionSize, size),
            CoilChange::SetSize(CoilSize::Pitch { pitch }) => f(Number::Pitch, pitch),
            CoilChange::SetSize(CoilSize::Height { height }) => f(Number::Height, height),
            CoilChange::SetAxis(_)
            | CoilChange::SetSection(_)
            | CoilChange::SetMode(_)
            | CoilChange::SetProfile(_) => {}
        },
        ModelingChange::Gear(change) => match change {
            GearChange::SetTeeth(teeth) => {
                let mut shown = f64::from(*teeth);
                f(Number::Teeth, &mut shown);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    *teeth = shown as u32;
                }
            }
            GearChange::SetModule(module) => f(Number::Module, module),
            GearChange::SetWidth(width) => f(Number::Width, width),
            GearChange::SetPlay(play) => f(Number::Play, play),
            GearChange::SetTurn(turn) => degrees(Number::Turn, turn, f),
            GearChange::SetBack(back) => f(Number::Back, back),
            GearChange::SetCenter(_) | GearChange::SetNewBody(_) | GearChange::SetType(_) => {}
        },
        ModelingChange::Combine(CombineChange::SetGap(gap)) => f(Number::Gap, gap),
        ModelingChange::Loft(LoftChange::SetStart(LoftEnd::Tangent { weight })) => {
            f(Number::StartWeight, weight);
        }
        ModelingChange::Loft(LoftChange::SetEnd(LoftEnd::Tangent { weight })) => {
            f(Number::EndWeight, weight);
        }
        ModelingChange::Sweep(SweepChange::SetPart(Some(part))) => match &mut part.length {
            PartLength::Distance(distance) => f(Number::Distance, distance),
            PartLength::Share(share) => f(Number::Share, share),
        },
        ModelingChange::Scale(ScaleChange::SetFactor(factor)) => f(Number::Factor, factor),
        ModelingChange::MoveFace(MoveFaceChange::SetDistance(distance)) => {
            f(Number::Travel, distance);
        }
        ModelingChange::MoveFace(MoveFaceChange::SetAngle(angle)) => {
            degrees(Number::DatumAngle, angle, f);
        }
        ModelingChange::Flange(change) => match change {
            FlangeChange::SetLength(length) => f(Number::Length, length),
            FlangeChange::SetAngle(angle) => degrees(Number::BendAngle, angle, f),
            FlangeChange::SetBendRadius(radius) => f(Number::BendRadius, radius),
            FlangeChange::SetInset([start, end]) => {
                f(Number::StartInset, start);
                f(Number::EndInset, end);
            }
            FlangeChange::SetReliefWidth(width) => f(Number::ReliefWidth, width),
            FlangeChange::SetReliefDepth(depth) => f(Number::ReliefDepth, depth),
            FlangeChange::SetGap(gap) => f(Number::CornerGap, gap),
            FlangeChange::SetEdges(_)
            | FlangeChange::SetPosition(_)
            | FlangeChange::SetRelief(_) => {}
        },
        ModelingChange::ContourFlange(change) => match change {
            ContourFlangeChange::SetWidth(width) => f(Number::Width, width),
            ContourFlangeChange::SetThickness(thickness) => f(Number::Thickness, thickness),
            ContourFlangeChange::SetBendRadius(radius) => f(Number::BendRadius, radius),
            ContourFlangeChange::SetCurve(_)
            | ContourFlangeChange::SetRightOf(_)
            | ContourFlangeChange::SetSide(_)
            | ContourFlangeChange::SetMode(_) => {}
        },
        ModelingChange::ConvertToSheet(change) => match change {
            ConvertToSheetChange::SetBendRadius(radius) => f(Number::BendRadius, radius),
            ConvertToSheetChange::SetGap(gap) => f(Number::CornerGap, gap),
            ConvertToSheetChange::SetRelief(relief) => f(Number::Relief, relief),
            ConvertToSheetChange::SetFace { .. } | ConvertToSheetChange::SetBends(_) => {}
        },
        ModelingChange::Thread(change) => match change {
            ThreadChange::SetDiameter(diameter) => f(Number::Diameter, diameter),
            ThreadChange::SetPitch(pitch) => f(Number::Pitch, pitch),
            ThreadChange::SetLength(ThreadLength::Distance { length }) => {
                f(Number::ThreadLength, length);
            }
            ThreadChange::SetPlay(play) => f(Number::Play, play),
            ThreadChange::SetFaces(_)
            | ThreadChange::SetKind(_)
            | ThreadChange::SetSize(_)
            | ThreadChange::SetLength(ThreadLength::WholeFace)
            | ThreadChange::SetLeftHanded(_)
            | ThreadChange::SetFlipped(_) => {}
        },
        ModelingChange::Lid(change) => match change {
            LidChange::SetThickness(thickness) => f(Number::Thickness, thickness),
            LidChange::SetLipHeight(height) => f(Number::LipHeight, height),
            LidChange::SetLipThickness(thickness) => f(Number::LipThickness, thickness),
            LidChange::SetGap(gap) => f(Number::Gap, gap),
            LidChange::SetSnapSize(size) => f(Number::SnapSize, size),
            LidChange::SetRim(_) | LidChange::SetSnap(_) => {}
        },
        // The numbers of a sketch are those of `sketch_writes`.
        ModelingChange::Sketch(_)
        | ModelingChange::Extrude(
            ExtrudeChange::SetSketchId(_)
            | ExtrudeChange::SetExtent(
                ExtrudeExtent::TwoSides { .. }
                | ExtrudeExtent::ThroughAll
                | ExtrudeExtent::UpToFace(_)
                | ExtrudeExtent::UpToDatum(_)
                | ExtrudeExtent::UpToNext
                | ExtrudeExtent::UpToNextBackward,
            )
            | ExtrudeChange::SetMode(_)
            | ExtrudeChange::SetRegions(_)
            | ExtrudeChange::SetFaces(_)
            | ExtrudeChange::SetFacesOriented(_)
            | ExtrudeChange::SetEndsOnPlane(_)
            | ExtrudeChange::SetOwnsFaces(_),
        )
        // A set comes with its numbers and goes with them.
        | ModelingChange::Fillet(
            FilletChange::SetTarget(_)
            | FilletChange::AddSet(_)
            | FilletChange::RemoveSet(_)
            | FilletChange::SetEdgesOf { .. }
            | FilletChange::SetEnd { end: None, .. },
        )
        | ModelingChange::Chamfer(
            ChamferChange::SetTarget(_)
            | ChamferChange::SetUneven(None)
            | ChamferChange::SetSides(_)
            | ChamferChange::SetFlip(_),
        )
        | ModelingChange::Datum(DatumChange::SetBase(_))
        | ModelingChange::Shell(ShellChange::SetFaces(_))
        | ModelingChange::Revolve(
            RevolveChange::SetSketchId(_)
            | RevolveChange::SetAxis(_)
            | RevolveChange::SetMode(_)
            | RevolveChange::SetRegions(_)
            | RevolveChange::SetExtent(RevolveExtent::OneSide | RevolveExtent::Symmetric)
            | RevolveChange::SetOwnsFaces(_),
        )
        | ModelingChange::Sweep(
            SweepChange::SetProfileSketch(_)
            | SweepChange::SetRegions(_)
            | SweepChange::SetPathSketch(_)
            | SweepChange::SetPath(_)
            | SweepChange::SetChain(_)
            | SweepChange::SetMode(_)
            | SweepChange::SetOrientation(_)
            | SweepChange::SetGuide(_)
            | SweepChange::SetAlong(_)
            | SweepChange::SetRound(None)
            | SweepChange::SetPart(None),
        )
        | ModelingChange::Loft(
            LoftChange::SetSections(_)
            | LoftChange::SetMode(_)
            | LoftChange::SetCenterline(_)
            | LoftChange::SetOwnsFaces(_)
            | LoftChange::SetPoints(_)
            | LoftChange::SetClosed(_)
            | LoftChange::SetFollowsTurns(_)
            | LoftChange::SetStart(LoftEnd::Free)
            | LoftChange::SetEnd(LoftEnd::Free)
            | LoftChange::SetMakesPlanes(_),
        )
        | ModelingChange::ToChamfer
        | ModelingChange::ToFillet
        | ModelingChange::Combine(
            CombineChange::SetTarget(_)
            | CombineChange::SetTools(_)
            | CombineChange::SetMode(_)
            | CombineChange::SetKeepTools(_),
        )
        | ModelingChange::Rib(
            RibChange::SetCurve(_) | RibChange::SetFlipped(_) | RibChange::SetSide(_),
        )
        | ModelingChange::Draft(
            DraftFacesChange::SetFaces(_)
            | DraftFacesChange::SetNeutral(_)
            | DraftFacesChange::SetFlipped(_),
        )
        | ModelingChange::DeleteFace(DeleteFaceChange::SetFaces(_))
        | ModelingChange::Split(SplitChange::SetBodies(_) | SplitChange::SetTool(_))
        | ModelingChange::Scale(ScaleChange::SetBodies(_) | ScaleChange::SetCenter(_))
        | ModelingChange::MoveFace(
            MoveFaceChange::SetFaces(_) | MoveFaceChange::SetAxis(_) | MoveFaceChange::SetKind(_),
        )
        | ModelingChange::OffsetFace(OffsetFaceChange::SetFaces(_))
        | ModelingChange::Import(_)
        | ModelingChange::Thicken(ThickenChange::SetFaces(_) | ThickenChange::SetMode(_)) => {}
    }
}

fn second_size(size: &mut SecondSize, f: Visit) {
    match size {
        SecondSize::Distance(distance) => f(Number::SecondDistance, distance),
        SecondSize::Angle(angle) => degrees(Number::ChamferAngle, angle, f),
    }
}

fn move_numbers(change: &mut MoveBodyChange, f: Visit) {
    match change {
        MoveBodyChange::SetPlacement(placement) => {
            let [x, y, z] = &mut placement.translation;
            let [rx, ry, rz] = &mut placement.rotation_deg;
            for (number, value) in [
                (Number::X, x),
                (Number::Y, y),
                (Number::Z, z),
                (Number::RotateX, rx),
                (Number::RotateY, ry),
                (Number::RotateZ, rz),
            ] {
                f(number, value);
            }
        }
        MoveBodyChange::MoveNumbers(moved) => {
            let shifts = [Number::X, Number::Y, Number::Z].into_iter();
            for (number, value) in shifts.zip(&mut moved.translation) {
                if let Some(value) = value {
                    f(number, value);
                }
            }
            let turns = [Number::RotateX, Number::RotateY, Number::RotateZ].into_iter();
            for (number, value) in turns.zip(moved.rotation_deg.iter_mut().flatten()) {
                f(number, value);
            }
        }
        MoveBodyChange::SetAlign(Some(align)) => f(Number::Offset, &mut align.offset),
        MoveBodyChange::SetBody { .. } | MoveBodyChange::SetAlign(None) => {}
    }
}

fn image_numbers(change: &mut ReferenceImageChange, f: Visit) {
    match change {
        ReferenceImageChange::SetPlacement {
            center: [x, y],
            rotation_deg,
        } => {
            f(Number::X, x);
            f(Number::Y, y);
            f(Number::Rotation, rotation_deg);
        }
        ReferenceImageChange::MoveNumbers(moved) => {
            let [x, y] = &mut moved.center;
            let numbers = [
                (Number::X, x),
                (Number::Y, y),
                (Number::Rotation, &mut moved.rotation_deg),
            ];
            for (number, value) in numbers {
                if let Some(value) = value {
                    f(number, value);
                }
            }
        }
        ReferenceImageChange::SetWidth(width) => f(Number::Width, width),
        ReferenceImageChange::SetOpacity(opacity) => f(Number::Opacity, opacity),
        ReferenceImageChange::SetPlane(_) | ReferenceImageChange::SetFlipped(_) => {}
    }
}

fn hole_numbers(change: &mut HoleChange, f: Visit) {
    match change {
        HoleChange::SetExtent(ExtrudeExtent::Blind { depth }) => f(Number::HoleDepth, depth),
        HoleChange::SetKind(HoleKind::Simple { diameter }) => f(Number::Diameter, diameter),
        HoleChange::SetKind(HoleKind::Counterbore {
            diameter,
            bore_diameter,
            bore_depth,
        }) => {
            f(Number::Diameter, diameter);
            f(Number::CounterboreDiameter, bore_diameter);
            f(Number::CounterboreDepth, bore_depth);
        }
        HoleChange::SetKind(HoleKind::Countersink {
            diameter,
            sink_diameter,
            angle,
        }) => {
            f(Number::Diameter, diameter);
            f(Number::CountersinkDiameter, sink_diameter);
            degrees(Number::CountersinkAngle, angle, f);
        }
        HoleChange::SetKind(HoleKind::Hexagon { width, turn }) => {
            f(Number::AcrossFlats, width);
            degrees(Number::Turn, turn, f);
        }
        HoleChange::SetKind(HoleKind::DShaft {
            diameter,
            flat,
            turn,
        }) => {
            f(Number::Diameter, diameter);
            f(Number::AcrossFlat, flat);
            degrees(Number::Turn, turn, f);
        }
        HoleChange::SetCylinder(Some(placed)) => {
            f(Number::FromEnd, &mut placed.distance);
            degrees(Number::Around, &mut placed.angle, f);
        }
        HoleChange::SetDrill(Some(drill)) => {
            if let HoleTip::Angle { angle } = &mut drill.tip {
                degrees(Number::TipAngle, angle, f);
            }
        }
        HoleChange::SetReferences(edges) => {
            for (edge, number) in edges.iter_mut().zip([Number::FromEdge1, Number::FromEdge2]) {
                f(number, &mut edge.distance);
            }
        }
        HoleChange::SetPlane(_)
        | HoleChange::SetCenters(_)
        | HoleChange::SetExtent(
            ExtrudeExtent::Symmetric { .. }
            | ExtrudeExtent::TwoSides { .. }
            | ExtrudeExtent::ThroughAll
            | ExtrudeExtent::UpToFace(_)
            | ExtrudeExtent::UpToDatum(_)
            | ExtrudeExtent::UpToNext
            | ExtrudeExtent::UpToNextBackward,
        )
        | HoleChange::SetPoints(_)
        | HoleChange::SetDrill(None)
        | HoleChange::SetSize(_)
        | HoleChange::SetThread(_)
        | HoleChange::SetConcentric(_)
        | HoleChange::SetAlong(_)
        | HoleChange::SetCylinder(None) => {}
    }
}

/// Whether `change` sets a field a review names. A set of edges is an object, whose edits a review
/// tells of once it is removed, a chamfer made of a fillet has no fillet to compare with, and no
/// dialog shows who owns a face.
const fn sets_a_field(change: &ModelingChange) -> bool {
    !matches!(
        change,
        ModelingChange::ToChamfer
            | ModelingChange::ToFillet
            | ModelingChange::Fillet(FilletChange::AddSet(_) | FilletChange::RemoveSet(_))
            | ModelingChange::Extrude(ExtrudeChange::SetOwnsFaces(_))
            | ModelingChange::Revolve(RevolveChange::SetOwnsFaces(_))
            | ModelingChange::Loft(LoftChange::SetOwnsFaces(_) | LoftChange::SetMakesPlanes(_))
    )
}

/// Whether `change` sets numbers and nothing beside them.
const fn is_only_numbers(change: &ModelingChange) -> bool {
    matches!(
        change,
        ModelingChange::Extrude(ExtrudeChange::SetTaper(_))
            | ModelingChange::Fillet(
                FilletChange::SetRadius(_)
                    | FilletChange::SetRadiusOf { .. }
                    | FilletChange::SetEndRadius { .. }
            )
            | ModelingChange::Chamfer(ChamferChange::SetDistance(_))
            | ModelingChange::Datum(DatumChange::SetOffset(_))
            | ModelingChange::Revolve(RevolveChange::SetAngle(_))
            | ModelingChange::Sweep(SweepChange::SetTwist(_) | SweepChange::SetTaper(_))
            | ModelingChange::Rib(RibChange::SetThickness(_))
            | ModelingChange::OffsetFace(OffsetFaceChange::SetOffset(_))
            | ModelingChange::Draft(DraftFacesChange::SetAngle(_))
            | ModelingChange::Move(
                MoveBodyChange::SetPlacement(_) | MoveBodyChange::MoveNumbers(_)
            )
            | ModelingChange::Gear(
                GearChange::SetTeeth(_)
                    | GearChange::SetModule(_)
                    | GearChange::SetWidth(_)
                    | GearChange::SetPlay(_)
                    | GearChange::SetTurn(_)
                    | GearChange::SetBack(_)
            )
            | ModelingChange::Combine(CombineChange::SetGap(_))
            | ModelingChange::Scale(ScaleChange::SetFactor(_))
            | ModelingChange::MoveFace(
                MoveFaceChange::SetDistance(_) | MoveFaceChange::SetAngle(_)
            )
            | ModelingChange::Flange(
                FlangeChange::SetLength(_)
                    | FlangeChange::SetAngle(_)
                    | FlangeChange::SetBendRadius(_)
                    | FlangeChange::SetInset(_)
                    | FlangeChange::SetReliefWidth(_)
                    | FlangeChange::SetReliefDepth(_)
                    | FlangeChange::SetGap(_)
            )
            | ModelingChange::ContourFlange(
                ContourFlangeChange::SetWidth(_)
                    | ContourFlangeChange::SetThickness(_)
                    | ContourFlangeChange::SetBendRadius(_)
            )
            | ModelingChange::ConvertToSheet(
                ConvertToSheetChange::SetBendRadius(_)
                    | ConvertToSheetChange::SetGap(_)
                    | ConvertToSheetChange::SetRelief(_)
            )
            | ModelingChange::Thread(
                ThreadChange::SetDiameter(_) | ThreadChange::SetPitch(_) | ThreadChange::SetPlay(_)
            )
            | ModelingChange::Lid(
                LidChange::SetThickness(_)
                    | LidChange::SetLipHeight(_)
                    | LidChange::SetLipThickness(_)
                    | LidChange::SetGap(_)
                    | LidChange::SetSnapSize(_)
            )
            | ModelingChange::ReferenceImage(
                ReferenceImageChange::SetPlacement { .. }
                    | ReferenceImageChange::MoveNumbers(_)
                    | ReferenceImageChange::SetWidth(_)
                    | ReferenceImageChange::SetOpacity(_)
            )
            | ModelingChange::Coil(
                CoilChange::SetDiameter(_)
                    | CoilChange::SetRevolutions(_)
                    | CoilChange::SetSectionSize(_)
            )
    )
}

/// `change` with every number at 1, which keeps the side a wall thickness has as its sign.
fn without_numbers(change: &Value) -> Option<ModelingChange> {
    let mut change = read(change)?;
    each_number(&mut change, &mut |_, value| *value = 1.0);
    Some(change)
}

/// The input a field names, one name for the depth of every hole.
const fn named(input: Input) -> Input {
    match input {
        Input::Number(Number::HoleDepth) => Input::Number(Number::Depth),
        input => input,
    }
}

/// The input of `operation` that a field of [`named`] stands for, as a hole holds its depth
/// under another one since it is drilled.
pub(crate) fn held_as(operation: &ModelingOperation, input: Input) -> Input {
    let drilled = Input::Number(Number::HoleDepth);
    if input == named(drilled) && !input.is_in(operation) && drilled.is_in(operation) {
        drilled
    } else {
        input
    }
}

/// The number `expression` stands for in `input` without reading a parameter. A dimension
/// tells no unit, so its expression stays.
fn plain_number(input: Input, expression: &Expression) -> Option<f64> {
    let unit = match input {
        Input::Number(number) => number.unit(),
        Input::SketchPattern { value, .. } => value.number().unit(),
        Input::SketchOffset | Input::TextHeight(_) => crate::number::Unit::Millimeter,
        Input::Dimension(_) => return None,
    };
    expression
        .is_plain()
        .then(|| expression.evaluate(unit, &[]).ok())?
}

/// The value the field of a dimension shows for the stored `value` of dimension `id`: a
/// diameter where the sketch shows one, degrees without their sign for an angle.
pub(crate) fn shown_dimension(operation: &ModelingOperation, id: Uuid, value: f64) -> f64 {
    let ModelingOperation::Sketch(sketch) = operation else {
        return value;
    };
    let constraint = sketch.constraints.iter().find(|(i, _)| *i == id);
    match constraint {
        Some((_, SketchConstraint::Angle { .. })) => value.abs().to_degrees(),
        Some(_) if sketch.shows_diameter(id) => value * 2.0,
        _ => value,
    }
}

/// The number `input` of `operation` stores, a dimension as its constraint has it.
pub(crate) fn stored(operation: &ModelingOperation, input: Input) -> Option<f64> {
    match (input, operation) {
        (Input::Number(number), _) => number.get(operation),
        (Input::Dimension(id), ModelingOperation::Sketch(sketch)) => {
            sketch.constraints.iter().find_map(|(i, c)| match c {
                SketchConstraint::Distance { value, .. }
                | SketchConstraint::PointLineDistance { value, .. }
                | SketchConstraint::Radius { value, .. }
                | SketchConstraint::ArmLength { value, .. }
                | SketchConstraint::Angle { radians: value, .. }
                    if *i == id =>
                {
                    Some(*value)
                }
                _ => None,
            })
        }
        (Input::SketchOffset, ModelingOperation::Sketch(sketch)) => Some(sketch.plane.offset()),
        (Input::TextHeight(id), ModelingOperation::Sketch(sketch)) => Some(sketch.text(id)?.height),
        (Input::SketchPattern { pattern, value }, ModelingOperation::Sketch(sketch)) => {
            value.get(&sketch.pattern(pattern)?.kind)
        }
        _ => None,
    }
}

/// The number the field `input` of `operation` shows for `value`, one a write of it stores,
/// `None` for an expression that reads a parameter.
fn shown_number(operation: &ModelingOperation, input: Input, value: &Value) -> Option<f64> {
    let Some(number) = value.as_f64() else {
        let expression: Expression = read(value)?;
        return expression
            .is_plain()
            .then(|| expression.evaluate(input.unit(operation), &[]).ok())?;
    };
    Some(match input {
        Input::Dimension(id) => shown_dimension(operation, id, number),
        _ => number,
    })
}

fn input_of(step: &Uuid, input: Input) -> Value {
    json!({ "step": step, "input": named(input) })
}

/// `object` with the name of its field.
fn field(mut object: Value, name: &str) -> Value {
    object["field"] = json!(name);
    object
}

/// The settings `change` sets in the sketch `step`. Where its points are is no field.
fn sketch_writes(step: &Uuid, change: &SketchChange) -> Vec<FieldWrite> {
    let write = |target, value| FieldWrite { target, value };
    match change {
        SketchChange::SetConstraintValue { id, value } => {
            vec![write(input_of(step, Input::Dimension(*id)), json!(value))]
        }
        SketchChange::SetBase(plane) => vec![write(
            json!({ "step": step, "field": SKETCH_PLANE }),
            plane_value(plane),
        )],
        SketchChange::SetOffset(distance) => {
            vec![write(input_of(step, Input::SketchOffset), json!(distance))]
        }
        SketchChange::SetPlane(plane) => vec![
            write(
                json!({ "step": step, "field": SKETCH_PLANE }),
                plane_value(plane),
            ),
            write(input_of(step, Input::SketchOffset), json!(plane.offset())),
        ],
        SketchChange::SetPattern { id, pattern } => {
            let values = PatternValue::of(&pattern.kind).iter();
            let writes = values.map(|value| {
                let input = Input::SketchPattern {
                    pattern: *id,
                    value: *value,
                };
                write(input_of(step, input), json!(value.get(&pattern.kind)))
            });
            writes.collect()
        }
        SketchChange::SetPolygon { id, polygon } => {
            vec![write(
                field(in_sketch(step, *id), "sides"),
                json!(polygon.sides),
            )]
        }
        SketchChange::SetCircleRadius { id, radius } => {
            vec![write(field(in_sketch(step, *id), "radius"), json!(radius))]
        }
        SketchChange::SetDistanceAxis { id, axis } => {
            vec![write(field(in_sketch(step, *id), "axis"), json!(axis))]
        }
        SketchChange::SetText { entity, change } => {
            let (name, value) = match change {
                TextChange::Height(height) => {
                    let target = input_of(step, Input::TextHeight(*entity));
                    return vec![write(target, json!(height))];
                }
                TextChange::Content(content) => ("content", json!(content)),
                TextChange::Font(font) => ("font", json!(font)),
                TextChange::Align(align) => ("align", json!(align)),
                TextChange::Stands(stands) => ("stands", json!(stands)),
                TextChange::Turned(turned) => ("turned", json!(turned)),
            };
            vec![write(field(in_sketch(step, *entity), name), value)]
        }
        SketchChange::AddPoint { .. }
        | SketchChange::MovePoint { .. }
        | SketchChange::SetPointFixed { .. }
        | SketchChange::DeletePoint { .. }
        | SketchChange::AddEntity { .. }
        | SketchChange::DeleteEntity { .. }
        | SketchChange::SetEntity { .. }
        | SketchChange::AddConstraint { .. }
        | SketchChange::DeleteConstraint { .. }
        | SketchChange::SetConstruction { .. }
        | SketchChange::SetDriven { .. }
        | SketchChange::SetAutomatic { .. }
        | SketchChange::PlaceDimension { .. }
        | SketchChange::DeletePattern { .. }
        | SketchChange::DeletePolygon { .. }
        | SketchChange::BreakPolygon { .. }
        | SketchChange::SetFillet { .. }
        | SketchChange::DeleteFillet { .. }
        | SketchChange::ReleaseFillet { .. }
        | SketchChange::SetConstraint { .. }
        | SketchChange::SetFromCircle { .. }
        | SketchChange::SettleCopies
        | SketchChange::AddSplinePoint { .. }
        | SketchChange::RemoveSplinePoint { .. }
        | SketchChange::SetSplineHandle { .. }
        | SketchChange::SetSplineClosed { .. }
        | SketchChange::KeepSize => Vec::new(),
    }
}

/// The field of the plane a sketch is on, whose offset is a number of its own.
const SKETCH_PLANE: &str = texts::untranslated("Sketch.SetPlane");

fn plane_value(plane: &SketchPlane) -> Value {
    let plane = SketchChange::SetPlane(plane.base().clone());
    json!(ModelingChange::Sketch(plane))
}

/// The value of the field `name` of the polygon, circle, text or dimension `id` in a sketch.
fn in_sketch_value(operation: &ModelingOperation, id: Uuid, name: &str) -> Option<Value> {
    let ModelingOperation::Sketch(sketch) = operation else {
        return None;
    };
    match (name, sketch.entity(id)) {
        ("sides", _) => Some(json!(sketch.polygon(id)?.sides)),
        ("radius", Some(SketchEntity::Circle { radius, .. })) => Some(json!(radius)),
        ("axis", _) => sketch.constraints.iter().find_map(|(i, c)| match c {
            SketchConstraint::Distance { axis, .. } if *i == id => Some(json!(axis)),
            _ => None,
        }),
        (name, Some(SketchEntity::Text(text))) => match name {
            "content" => Some(json!(text.content)),
            "font" => Some(json!(text.font)),
            "align" => Some(json!(text.align)),
            "stands" => Some(json!(text.stands)),
            "turned" => Some(json!(text.turned)),
            _ => None,
        },
        _ => None,
    }
}

/// The change that sets the field `name` of the polygon, circle, text or dimension `id` in a sketch.
fn in_sketch_change(
    operation: &ModelingOperation,
    id: Uuid,
    name: &str,
    value: &Value,
) -> Option<ModelingChange> {
    let ModelingOperation::Sketch(sketch) = operation else {
        return None;
    };
    let text = |change| {
        sketch.text(id)?;
        Some(SketchChange::SetText { entity: id, change })
    };
    let change = match name {
        "content" => text(TextChange::Content(read(value)?))?,
        "font" => text(TextChange::Font(read(value)?))?,
        "align" => text(TextChange::Align(read(value)?))?,
        "stands" => text(TextChange::Stands(read(value)?))?,
        "turned" => text(TextChange::Turned(read(value)?))?,
        "sides" => SketchChange::SetPolygon {
            id,
            polygon: SketchPolygon {
                sides: read(value)?,
                ..*sketch.polygon(id)?
            },
        },
        "radius" => SketchChange::SetCircleRadius {
            id,
            radius: value.as_f64()?,
        },
        "axis" => SketchChange::SetDistanceAxis {
            id,
            axis: read(value)?,
        },
        _ => return None,
    };
    Some(ModelingChange::Sketch(change))
}

fn step_of<'d>(data: &'d PersistentData, target: &Value) -> Option<&'d Step> {
    let id = uuid_at(target, "step")?;
    data.steps().iter().find(|s| s.id == id)
}

impl FieldWrites for ModelingModule {
    fn field_writes(args: &ModelingTransaction) -> Vec<FieldWrite> {
        let (target, value) = match args {
            ModelingTransaction::Edit {
                step_id,
                change: ModelingChange::Sketch(change),
            } => return sketch_writes(step_id, change),
            ModelingTransaction::Edit { step_id, change } => {
                let mut writes = Vec::new();
                each_number(&mut change.clone(), &mut |number, value| {
                    writes.push(FieldWrite {
                        target: input_of(step_id, Input::Number(number)),
                        value: json!(value),
                    });
                });
                if is_only_numbers(change) || !sets_a_field(change) {
                    return writes;
                }
                if let (Some(field), Ok(value)) = (field_name(change), serde_json::to_value(change))
                {
                    let target = setting_of(step_id, &field, set_of(change));
                    writes.push(FieldWrite { target, value });
                }
                return writes;
            }
            ModelingTransaction::SetExpression {
                step_id,
                input,
                expression,
                ..
            } => {
                let number = expression.as_ref().and_then(|e| plain_number(*input, e));
                let value = number.map_or_else(|| json!(expression), |number| json!(number));
                (input_of(step_id, *input), value)
            }
            ModelingTransaction::Rename(Rename { id, new_name }) => {
                (json!({ "step": id, "field": "name" }), json!(new_name))
            }
            ModelingTransaction::Suppress {
                step_id,
                suppressed,
            } => (
                json!({ "step": step_id, "field": "suppressed" }),
                json!(suppressed),
            ),
            ModelingTransaction::SetParameter(Parameter {
                name, expression, ..
            }) => (json!({ "parameter": name }), json!(expression)),
            ModelingTransaction::SetUnits(units) => (json!({ "field": "units" }), json!(units)),
            ModelingTransaction::SetBodyMaterial(SetBodyMaterial { id, material }) => {
                (body_material_target(id), json!(material))
            }
            ModelingTransaction::ClearBody(ClearBody {
                id,
                entry: BodyEntry::Material,
            }) => (body_material_target(id), json!(CLEARED)),
            ModelingTransaction::SetFlatPattern { body, pattern } => {
                (flat_pattern_target(body), json!(pattern))
            }
            ModelingTransaction::ClearBody(_)
            | ModelingTransaction::Create(_)
            | ModelingTransaction::Delete(_)
            | ModelingTransaction::Reorder(_)
            | ModelingTransaction::RenameBody(_)
            | ModelingTransaction::RenameParameter { .. }
            | ModelingTransaction::DeleteParameter { .. }
            | ModelingTransaction::ReplaceReferences { .. }
            | ModelingTransaction::MarkPieces { .. }
            | ModelingTransaction::Group { .. }
            | ModelingTransaction::RenameFolder { .. }
            | ModelingTransaction::Ungroup { .. }
            | ModelingTransaction::MoveFolder { .. } => return Vec::new(),
        };
        vec![FieldWrite { target, value }]
    }

    fn writes_whole(args: &ModelingTransaction) -> bool {
        let ModelingTransaction::Edit { change, .. } = args else {
            return false;
        };
        matches!(
            change,
            ModelingChange::Move(
                MoveBodyChange::SetPlacement(_)
                    | MoveBodyChange::MoveNumbers(_)
                    | MoveBodyChange::SetAlign(Some(_))
            ) | ModelingChange::ReferenceImage(
                ReferenceImageChange::SetPlacement { .. } | ReferenceImageChange::MoveNumbers(_)
            ) | ModelingChange::Sweep(
                SweepChange::SetRound(Some(_)) | SweepChange::SetPart(Some(_))
            ) | ModelingChange::Flange(FlangeChange::SetInset(_))
                | ModelingChange::Fillet(FilletChange::SetEnd { end: Some(_), .. })
                | ModelingChange::Sketch(
                    SketchChange::SetPlane(_)
                        | SketchChange::SetPattern { .. }
                        | SketchChange::SetPolygon { .. }
                )
        )
    }

    fn touches(args: &ModelingTransaction) -> Vec<Value> {
        let (step_id, name, set) = match args {
            ModelingTransaction::SetExpression {
                step_id,
                input: Input::Number(number),
                ..
            } => match number {
                Number::SecondDistance | Number::ChamferAngle => (step_id, CHAMFER_TYPE, None),
                Number::EndRadius => (step_id, FILLET_END, None),
                Number::EndRadiusOf(set) => (step_id, FILLET_END, Some(*set)),
                _ => return Vec::new(),
            },
            ModelingTransaction::Edit { step_id, change } => match change {
                ModelingChange::Chamfer(
                    ChamferChange::SetSecondSize(_)
                    | ChamferChange::SetSides(_)
                    | ChamferChange::SetFlip(_),
                ) => (step_id, CHAMFER_TYPE, None),
                ModelingChange::Fillet(FilletChange::SetEndRadius { set, .. }) => {
                    (step_id, FILLET_END, *set)
                }
                _ => return Vec::new(),
            },
            _ => return Vec::new(),
        };
        vec![setting_of(step_id, name, set)]
    }

    fn goes_along(target: &Value, args: &ModelingTransaction) -> bool {
        let field = target.get("field").and_then(Value::as_str);
        if !field.is_some_and(|field| field.contains('.')) {
            return false;
        }
        let number = match args {
            ModelingTransaction::Edit { step_id, change } if is_only_numbers(change) => step_id,
            ModelingTransaction::SetExpression {
                step_id,
                input: Input::Number(_),
                ..
            } => step_id,
            _ => return Self::touches(args).contains(target),
        };
        uuid_at(target, "step") == Some(*number)
    }

    fn write_rest(
        data: &PersistentData,
        target: &Value,
        value: &Value,
        along: &[ModelingTransaction],
        _: &[FieldWrite],
    ) -> Vec<ModelingTransaction> {
        let Some((step, change)) = step_of(data, target).zip(read(value)) else {
            return Vec::new();
        };
        let mut lacks = numbers_of(&change);
        lacks.retain(|number| !held_as(&step.operation, *number).is_in(&step.operation));
        if lacks.is_empty() {
            return Vec::new();
        }
        let goes = |args: &&ModelingTransaction| match args {
            ModelingTransaction::SetExpression { input, .. } => lacks.contains(&named(*input)),
            ModelingTransaction::Edit { change, .. } => {
                let numbers = numbers_of(change);
                numbers.iter().all(|number| lacks.contains(number))
            }
            _ => false,
        };
        along.iter().filter(goes).cloned().collect()
    }

    fn write_field(
        data: &PersistentData,
        target: &Value,
        value: &Value,
    ) -> Option<ModelingTransaction> {
        if let Some(id) = body_of_target(target) {
            if value == CLEARED {
                let entry = BodyEntry::Material;
                return Some(ModelingTransaction::ClearBody(ClearBody { id, entry }));
            }
            return Some(ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
                id,
                material: read(value)?,
            }));
        }
        if let Some(body) = flat_body_of_target(target) {
            let pattern = read(value)?;
            return Some(ModelingTransaction::SetFlatPattern { body, pattern });
        }
        if let Some(name) = target.get("parameter") {
            return Some(ModelingTransaction::SetParameter(Parameter {
                id: Uuid::new_v4(),
                name: name.as_str()?.to_string(),
                expression: read(value)?,
            }));
        }
        let Some(step_id) = uuid_at(target, "step") else {
            return (target.get("field")? == "units")
                .then(|| read(value).map(ModelingTransaction::SetUnits))
                .flatten();
        };
        let step = step_of(data, target)?;
        if let Some(input) = target.get("input") {
            let input = held_as(&step.operation, read(input)?);
            // A plain expression stores its number and drops the expression the field held.
            let expression = match (value.as_f64(), input) {
                (Some(number), Input::Dimension(id)) => {
                    Some(shown_dimension(&step.operation, id, number))
                }
                (number, _) => number,
            }
            .map(|number| Expression::new(number.to_string(), Units::default()));
            let set = ModelingTransaction::SetExpression {
                step_id,
                input,
                expression: expression.map_or_else(|| read(value), |e| Some(Some(e)))?,
                settled: None,
            };
            return data.settled(vec![set]).pop();
        }
        let field = target.get("field")?.as_str()?;
        if let Some(id) = uuid_at(target, "sketch") {
            let change = in_sketch_change(&step.operation, id, field, value)?;
            return Some(ModelingTransaction::Edit { step_id, change });
        }
        match field {
            "name" => Some(ModelingTransaction::Rename(Rename {
                id: step_id,
                new_name: value.as_str()?.to_string(),
            })),
            "suppressed" => Some(ModelingTransaction::Suppress {
                step_id,
                suppressed: value.as_bool()?,
            }),
            field => {
                let mut change: ModelingChange = read(value)?;
                // The numbers are fields of their own, so those the step holds stay.
                each_number(&mut change, &mut |number, value| {
                    let Input::Number(number) =
                        held_as(&step.operation, named(Input::Number(number)))
                    else {
                        return;
                    };
                    if let Some(held) = number.get(&step.operation) {
                        *value = held;
                    }
                });
                if let ModelingChange::Sketch(SketchChange::SetPlane(plane)) = change {
                    let change = ModelingChange::Sketch(SketchChange::SetBase(plane));
                    return (field == SKETCH_PLANE)
                        .then_some(ModelingTransaction::Edit { step_id, change });
                }
                (field_name(&change)? == field)
                    .then_some(ModelingTransaction::Edit { step_id, change })
            }
        }
    }

    fn field_value(data: &PersistentData, target: &Value, written: &Value) -> Option<Value> {
        if let Some(id) = body_of_target(target) {
            let held = data.stored_material(&id).map(|material| json!(material));
            // A body without an entry holds what dropping it stores, so the other side can be chosen.
            return Some(held.unwrap_or_else(|| json!(CLEARED)));
        }
        if let Some(body) = flat_body_of_target(target) {
            return Some(json!(data.stored_flat_pattern(&body)));
        }
        if let Some(name) = target.get("parameter") {
            return data
                .parameters()
                .iter()
                .find(|p| json!(p.name) == *name)
                .map(|p| json!(p.expression));
        }
        if uuid_at(target, "step").is_none() {
            return (target.get("field")? == "units").then(|| json!(data.units()));
        }
        let step = step_of(data, target)?;
        if let Some(input) = target.get("input") {
            let input = held_as(&step.operation, read(input)?);
            let typed = step.live_expressions().find(|(i, _)| **i == input);
            return typed.map_or_else(
                || stored(&step.operation, input).map(|number| json!(number)),
                |(_, expression)| Some(json!(expression)),
            );
        }
        let field = target.get("field")?.as_str()?;
        if let Some(id) = uuid_at(target, "sketch") {
            return in_sketch_value(&step.operation, id, field);
        }
        match (field, &step.operation) {
            ("name", _) => Some(json!(step.name)),
            ("suppressed", _) => Some(json!(step.suppressed)),
            (SKETCH_PLANE, ModelingOperation::Sketch(sketch)) => Some(plane_value(&sketch.plane)),
            (CHAMFER_TYPE, ModelingOperation::Chamfer(chamfer)) => {
                let kind = ChamferChange::SetUneven(chamfer.uneven.clone());
                Some(json!(ModelingChange::Chamfer(kind)))
            }
            (FILLET_END, ModelingOperation::Fillet(fillet)) => {
                let set = uuid_at(target, "set");
                if let Some(set) = set {
                    fillet.set(set)?;
                }
                let end = fillet.end_of(set).cloned().map(Box::new);
                Some(json!(ModelingChange::Fillet(FilletChange::SetEnd {
                    set,
                    end
                })))
            }
            (field, _) => setting(&step.operation, field, written),
        }
    }

    fn same_value(data: &PersistentData, target: &Value, a: &Value, b: &Value) -> bool {
        if a == b {
            return true;
        }
        if let Some(input) = target.get("input") {
            let shown = |value| {
                let operation = &step_of(data, target)?.operation;
                shown_number(operation, held_as(operation, read(input)?), value)
            };
            // An angle or a diameter comes back from its field with a rounding error.
            return shown(a)
                .zip(shown(b))
                .is_some_and(|(a, b)| (a - b).abs() <= 1e-12 * a.abs().max(b.abs()));
        }
        if a.is_null() || b.is_null() {
            let field = target.get("field").and_then(Value::as_str);
            return matches!(field, Some(CHAMFER_TYPE | FILLET_END)) && has_part(a) == has_part(b);
        }
        if target.get("sketch").is_some() {
            // Each branch solved the sketch for itself.
            let radii = a.as_f64().zip(b.as_f64());
            return radii.is_some_and(|(a, b)| (a - b).abs() <= SAME_RADIUS);
        }
        let has_numbers = target.get("step").is_some() && a.is_object() && b.is_object();
        has_numbers
            && without_numbers(a)
                .zip(without_numbers(b))
                .is_some_and(|(a, b)| a == b)
    }
}

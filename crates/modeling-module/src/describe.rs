//! How the objects, fields and values of a part read in a review, in the words of its dialogs.

use crate::expression::{self, Expression, Parameter};
use crate::fields::{body_of_target, flat_body_of_target, held_as, shown_dimension};
use crate::flat_pattern::FlatPattern;
use crate::history_hooks::{read, uuid_at};
use crate::number::{Input, Unit};
use crate::number_text::{value_in, with_unit};
use crate::operation::{
    chamfer::{ChamferChange, ChamferTarget, SecondSize},
    coil::{CoilChange, CoilSection, CoilSize},
    combine::{CombineChange, CombineMode},
    contour_flange::{ContourFlangeChange, WidthSide},
    convert_to_sheet::ConvertToSheetChange,
    datum::{DatumChange, DatumKind},
    delete_face::DeleteFaceChange,
    draft::DraftFacesChange,
    extrude::{ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection},
    fillet::{FilletChange, FilletTarget},
    flange::{FlangeChange, FlangePosition, Relief},
    gear::{GearCenter, GearChange, GearType},
    hole::{HoleChange, HoleKind, HoleTip},
    import::ImportChange,
    lid::LidChange,
    loft::{LoftChange, LoftEnd},
    move_body::MoveBodyChange,
    move_face::{MoveFaceChange, MoveFaceKind},
    offset_face::OffsetFaceChange,
    pattern::{Pattern, PatternChange},
    reference_image::ReferenceImageChange,
    revolve::{RevolveChange, RevolveExtent},
    rib::{RibChange, RibSide},
    scale::{ScaleCenter, ScaleChange},
    shell::ShellChange,
    sketch::{DistanceAxis, Plane, SketchChange, SketchConstraint, SketchPlane},
    sketch_text::{SketchFont, TextAlign, TextPlace},
    split::{SplitChange, SplitTool},
    sweep::{CurveChain, PartLength, RoundProfile, SweepChange, SweepOrientation},
    thicken::ThickenChange,
    thread_step::{ThreadChange, ThreadKind, ThreadLength},
    ModelingChange, ModelingOperation,
};
use crate::persistent_data::{PersistentData, Step};
use serde_json::Value;
use uuid::Uuid;

fn step<'d>(data: &'d PersistentData, object: &Value) -> Option<&'d Step> {
    let id = uuid_at(object, "step").or_else(|| uuid_at(object, "before"))?;
    data.steps().iter().find(|s| s.id == id)
}

/// The name of the step or parameter that holds `object`, or of a further set of a fillet as its
/// dialog counts them.
pub fn object_name(data: &PersistentData, object: &Value) -> Option<String> {
    let set = uuid_at(object, "set").filter(|_| object.get("field").is_none());
    if let Some((set, step)) = set.zip(step(data, object)) {
        let ModelingOperation::Fillet(fillet) = &step.operation else {
            return None;
        };
        let place = fillet.more_sets.iter().position(|s| s.id == set)?;
        return Some(format!("Set {} of {}", place + 2, step.name));
    }
    object.get("parameter").map_or_else(
        || step(data, object).map(|step| step.name.clone()),
        |name| name.as_str().map(str::to_string),
    )
}

/// The label of the field `target`.
#[allow(clippy::match_same_arms, clippy::too_many_lines)] // One line for each step.
pub fn field_name(data: &PersistentData, target: &Value) -> Option<String> {
    if target.get("parameter").is_some() {
        return Some("Value".into());
    }
    if let Some(input) = target.get("input") {
        let input = read(input)?;
        let step = step(data, target);
        let label = match (input, step.map(|s| &s.operation)) {
            (Input::Dimension(id), Some(ModelingOperation::Sketch(sketch))) => {
                let constraint = sketch.constraints.iter().find(|(i, _)| *i == id);
                match constraint.map(|(_, c)| c) {
                    Some(SketchConstraint::Angle { .. }) => "Angle",
                    Some(SketchConstraint::Radius { .. }) if sketch.shows_diameter(id) => {
                        "Diameter"
                    }
                    Some(SketchConstraint::Radius { .. }) => "Radius",
                    Some(SketchConstraint::ArmLength { .. }) => "Arm length",
                    _ => input.label(),
                }
            }
            _ => input.label(),
        };
        return Some(label.into());
    }
    if body_of_target(target).is_some() {
        return Some("Material".into());
    }
    if flat_body_of_target(target).is_some() {
        return Some("Flat pattern".into());
    }
    let label = match target.get("field")?.as_str()? {
        "name" => "Name",
        "units" => "Units",
        "suppressed" => "Suppressed",
        "sides" => "Sides",
        // A circle shows its diameter, as its dimension does.
        "radius" => "Diameter",
        "Extrude.SetExtent" | "Hole.SetExtent" | "Revolve.SetExtent" => "Extent",
        "Extrude.SetMode"
        | "Revolve.SetMode"
        | "Sweep.SetMode"
        | "Loft.SetMode"
        | "Coil.SetMode"
        | "Thicken.SetMode"
        | "Gear.SetNewBody"
        | "Combine.SetMode"
        | "ContourFlange.SetMode" => "Operation",
        "Gear.SetType" | "Thread.SetKind" => "Type",
        "Loft.SetPoints" => "Points",
        "Loft.SetClosed" => "Closed",
        "Loft.SetFollowsTurns" => "Follow turned sections",
        "Loft.SetStart" => "Start",
        "Loft.SetEnd" => "End",
        "Sweep.SetPart" => "Part of the path",
        "Hole.SetAlong" => "Direction",
        "Hole.SetCylinder" => "Place on the cylinder",
        "Split.SetBodies" | "Scale.SetBodies" => "Bodies",
        "Split.SetTool" => "Split with",
        "Scale.SetCenter" => "Center",
        "Import.ReplaceFile" => "File",
        "MoveFace.SetFaces" | "Thread.SetFaces" => "Faces",
        "MoveFace.SetAxis" => "Axis",
        "MoveFace.SetKind" => "Type",
        "Flange.SetEdges" => "Edges",
        "Flange.SetPosition" => "Position",
        "Flange.SetRelief" => "Relief",
        "ContourFlange.SetCurve" | "ContourFlange.SetRightOf" => "Curve",
        "ContourFlange.SetSide" => "Width goes",
        "ConvertToSheet.SetFace" => "Face",
        "ConvertToSheet.SetBends" => "Bends",
        "Thread.SetSize" => "Size",
        "Thread.SetLength" => "Extent",
        "Thread.SetLeftHanded" => "Left hand",
        "Thread.SetFlipped" => "Flip",
        "Extrude.SetRegions"
        | "Revolve.SetRegions"
        | "Sweep.SetRegions"
        | "Sweep.SetRound"
        | "Coil.SetProfile"
        | "Extrude.SetSketchId"
        | "Revolve.SetSketchId"
        | "Sweep.SetProfileSketch" => "Profile",
        "Extrude.SetFaces"
        | "Shell.SetFaces"
        | "Draft.SetFaces"
        | "DeleteFace.SetFaces"
        | "OffsetFace.SetFaces"
        | "Thicken.SetFaces" => "Faces",
        "axis" | "Extrude.SetFacesOriented" | "Extrude.SetEndsOnPlane" => "Direction",
        "Fillet.SetTarget" | "Fillet.SetEdgesOf" | "Chamfer.SetTarget" => "Edges",
        "Fillet.SetEnd" => "Change along the edge",
        "Chamfer.SetUneven" | "Chamfer.SetSecondSize" => "Chamfer type",
        "Chamfer.SetSides" => "Chamfer sides",
        "Draft.SetNeutral" => "Neutral plane",
        "Sketch.SetPlane" | "Datum.SetBase" | "Hole.SetPlane" | "ReferenceImage.SetPlane" => {
            "Plane"
        }
        "Datum.SetKind" | "Hole.SetKind" | "Pattern.Set" => "Type",
        "Hole.SetCenters" | "Hole.SetPoints" => "Centers",
        "Hole.SetReferences" => "From edges",
        "Hole.SetDrill" => "Bottom",
        "Hole.SetSize" => "Size",
        "Hole.SetThread" => "Thread",
        "Hole.SetConcentric" => "Round edge",
        "Shell.SetThickness" | "Thicken.SetThickness" => "Side",
        "Rib.SetSide" => "Thickness goes",
        "Revolve.SetAxis" | "Coil.SetAxis" => "Axis",
        "Sweep.SetPathSketch" | "Sweep.SetPath" | "Sweep.SetAlong" => "Path",
        "Sweep.SetChain" => "Chain selection",
        "Sweep.SetOrientation" => "Orientation",
        "Sweep.SetGuide" => "Guide rail",
        "Loft.SetSections" => "Sections",
        "Loft.SetCenterline" => "Centerline",
        "Move.SetBody" => "Body",
        "Move.SetAlign" | "align" => "Align",
        "Gear.SetCenter" => "Center",
        "content" => "Text",
        "font" => "Font",
        "stands" => "Stands",
        "turned" => "On the other side of the curve",
        "ReferenceImage.SetFlipped" | "Chamfer.SetFlip" | "Rib.SetFlipped" | "Draft.SetFlipped" => {
            "Flip"
        }
        "Rib.SetCurve" => "Curve",
        "Lid.SetRim" => "Rim",
        "Lid.SetSnap" => "Snap fit",
        "Combine.SetTarget" => "Body to keep",
        "Combine.SetTools" => "Other bodies",
        "Combine.SetKeepTools" => "Keep the other bodies too",
        "Coil.SetSize" => "Size by",
        "Coil.SetSection" => "Section",
        _ => return None,
    };
    Some(label.into())
}

const fn yes(yes: bool) -> &'static str {
    if yes {
        "Yes"
    } else {
        "No"
    }
}

/// `count` of `one`, as `1 edge` and `3 edges`.
fn counted(count: usize, one: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    }
}

const fn datum(kind: &DatumKind) -> &'static str {
    match kind {
        DatumKind::Offset => "Offset",
        DatumKind::Angle { .. } => "Angle",
        DatumKind::Midway { .. } => "Midway",
        DatumKind::Points { .. } => "3 points",
        DatumKind::LineAndPoint { .. } => "Edge + point",
        DatumKind::Tangent { .. } => "Tangent",
        DatumKind::Axis(_) => "Axis",
        DatumKind::Point(_) => "Point",
    }
}

const fn extent(extent: &ExtrudeExtent) -> &'static str {
    match extent {
        ExtrudeExtent::Blind { .. } => "Distance",
        ExtrudeExtent::Symmetric { .. } => "Symmetric",
        ExtrudeExtent::TwoSides { .. } => "Two sides",
        ExtrudeExtent::ThroughAll => "All",
        ExtrudeExtent::UpToFace(_) | ExtrudeExtent::UpToDatum(_) => "To face",
        ExtrudeExtent::UpToNext => "To next",
        ExtrudeExtent::UpToNextBackward => "To next, flipped",
    }
}

const fn operation(mode: ExtrudeMode) -> &'static str {
    match mode {
        ExtrudeMode::Add => "Add",
        ExtrudeMode::Subtract => "Subtract",
        ExtrudeMode::NewBody => "New body",
    }
}

fn regions(regions: &RegionSelection) -> String {
    match regions {
        RegionSelection::All => "Whole sketch".into(),
        RegionSelection::Regions(regions) => counted(regions.len(), "region"),
    }
}

fn plane(data: &PersistentData, plane: &SketchPlane) -> String {
    match plane {
        SketchPlane::World(Plane::XY) => "XY plane".into(),
        SketchPlane::World(Plane::YZ) => "YZ plane".into(),
        SketchPlane::World(Plane::XZ) => "XZ plane".into(),
        SketchPlane::Offset { base, distance } => {
            let distance = with_unit(data.units(), Unit::Millimeter, *distance);
            format!("{distance} from {}", self::plane(data, base))
        }
        SketchPlane::Datum(id) => named(data, *id),
        SketchPlane::Face { reference, .. } => {
            format!("Face of {}", named(data, reference.name.step))
        }
    }
}

/// The name of the step `id`, also of one that is gone.
fn named(data: &PersistentData, id: Uuid) -> String {
    let step = data.steps().iter().find(|s| s.id == id);
    step.map_or_else(|| "a deleted step".into(), |step| step.name.clone())
}

/// Names every change, so that a new one does not compile before it has a text here or says that
/// no words fit it.
#[allow(clippy::too_many_lines, reason = "one match names every change")]
fn change_text(data: &PersistentData, change: &ModelingChange) -> Option<String> {
    let text = match change {
        ModelingChange::Sketch(change) => return sketch_text(data, change),
        ModelingChange::Extrude(change) => match change {
            ExtrudeChange::SetSketchId(id) => return Some(named(data, *id)),
            ExtrudeChange::SetExtent(e) => extent(e),
            ExtrudeChange::SetMode(mode) => mode.map_or("Automatic", operation),
            ExtrudeChange::SetRegions(r) => return Some(regions(r)),
            ExtrudeChange::SetFaces(faces) => return Some(counted(faces.len(), "face")),
            ExtrudeChange::SetFacesOriented(_)
            | ExtrudeChange::SetEndsOnPlane(_)
            | ExtrudeChange::SetOwnsFaces(_)
            | ExtrudeChange::SetTaper(_) => return None,
        },
        ModelingChange::Fillet(change) => return fillet_text(change),
        ModelingChange::Chamfer(change) => return chamfer_text(change),
        ModelingChange::Datum(change) => match change {
            DatumChange::SetBase(base) => return Some(plane(data, base)),
            DatumChange::SetKind(kind) => datum(kind),
            DatumChange::SetOffset(_) => return None,
        },
        ModelingChange::Hole(change) => return hole_text(data, change),
        ModelingChange::Shell(change) => match change {
            ShellChange::SetThickness(thickness) if *thickness < 0.0 => "Inward",
            ShellChange::SetThickness(_) => "Outward",
            ShellChange::SetFaces(faces) => return Some(counted(faces.len(), "face")),
        },
        ModelingChange::Revolve(change) => match change {
            RevolveChange::SetSketchId(id) => return Some(named(data, *id)),
            RevolveChange::SetMode(mode) => operation(*mode),
            RevolveChange::SetRegions(r) => return Some(regions(r)),
            RevolveChange::SetExtent(RevolveExtent::OneSide) => "One side",
            RevolveChange::SetExtent(RevolveExtent::Symmetric) => "Symmetric",
            RevolveChange::SetExtent(RevolveExtent::TwoSides { .. }) => "Two sides",
            RevolveChange::SetAxis(_)
            | RevolveChange::SetAngle(_)
            | RevolveChange::SetOwnsFaces(_) => return None,
        },
        ModelingChange::Sweep(change) => return sweep_text(data, change),
        ModelingChange::Loft(change) => match change {
            LoftChange::SetSections(sections) => {
                return Some(counted(sections.len(), "section"));
            }
            LoftChange::SetMode(mode) => operation(*mode),
            LoftChange::SetCenterline(line) => return Some(curves(line)),
            LoftChange::SetPoints(points) => return Some(counted(points.len(), "point")),
            LoftChange::SetClosed(on) | LoftChange::SetFollowsTurns(on) => yes(*on),
            LoftChange::SetStart(end) | LoftChange::SetEnd(end) => match end {
                LoftEnd::Free => "Free",
                LoftEnd::Tangent { .. } => "Tangent",
            },
            LoftChange::SetOwnsFaces(_) | LoftChange::SetMakesPlanes(_) => return None,
        },
        ModelingChange::Pattern(PatternChange::Set(pattern)) => match pattern {
            Pattern::Mirror { .. } => "Mirror",
            Pattern::Linear { second: None, .. } => "Linear",
            Pattern::Linear { .. } => "Linear in two directions",
            Pattern::Circular { .. } => "Circular",
        },
        ModelingChange::Move(change) => match change {
            MoveBodyChange::SetBody { body: None, .. } => "None",
            MoveBodyChange::SetBody { body: Some(_), .. }
            | MoveBodyChange::SetPlacement(_)
            | MoveBodyChange::MoveNumbers(_) => return None,
            MoveBodyChange::SetAlign(align) => match align.as_deref() {
                None => "None",
                Some(align) if align.from.is_none() || align.to.is_none() => "Not picked yet",
                Some(align) if align.flip => "Aligned, flipped",
                Some(_) => "Aligned",
            },
        },
        ModelingChange::Split(change) => match change {
            SplitChange::SetBodies(bodies) => return Some(counted_bodies(bodies.len())),
            SplitChange::SetTool(tool) => match tool {
                None => "None",
                Some(SplitTool::World(p)) => return Some(plane(data, &SketchPlane::World(*p))),
                Some(SplitTool::Datum(id)) => return Some(named(data, *id)),
                Some(SplitTool::Face(_)) => "A face",
            },
        },
        ModelingChange::Scale(change) => match change {
            ScaleChange::SetBodies(bodies) => return Some(counted_bodies(bodies.len())),
            ScaleChange::SetCenter(ScaleCenter::Bodies) => "The middle of the bodies",
            ScaleChange::SetCenter(ScaleCenter::Origin) => "Origin",
            ScaleChange::SetCenter(ScaleCenter::Vertex(None)) => "None",
            ScaleChange::SetCenter(ScaleCenter::Vertex(Some(_))) => "A corner",
            ScaleChange::SetFactor(_) => return None,
        },
        ModelingChange::Import(ImportChange::ReplaceFile(import)) => {
            return Some(import.file_name.clone())
        }
        ModelingChange::MoveFace(change) => match change {
            MoveFaceChange::SetFaces(faces) => return Some(counted(faces.len(), "face")),
            MoveFaceChange::SetKind(MoveFaceKind::Along) => "Move",
            MoveFaceChange::SetKind(MoveFaceKind::Turn) => "Turn",
            MoveFaceChange::SetAxis(_)
            | MoveFaceChange::SetDistance(_)
            | MoveFaceChange::SetAngle(_) => return None,
        },
        ModelingChange::Flange(change) => match change {
            FlangeChange::SetEdges(edges) => return Some(counted(edges.len(), "edge")),
            FlangeChange::SetPosition(FlangePosition::Beyond) => "Beyond edge",
            FlangeChange::SetPosition(FlangePosition::Flush) => "Flush",
            FlangeChange::SetRelief(Relief::None) => "None",
            FlangeChange::SetRelief(Relief::Square) => "Square",
            FlangeChange::SetRelief(Relief::Round) => "Round",
            FlangeChange::SetLength(_)
            | FlangeChange::SetAngle(_)
            | FlangeChange::SetBendRadius(_)
            | FlangeChange::SetInset(_)
            | FlangeChange::SetReliefWidth(_)
            | FlangeChange::SetReliefDepth(_)
            | FlangeChange::SetGap(_) => return None,
        },
        ModelingChange::ContourFlange(change) => match change {
            ContourFlangeChange::SetCurve(line) => return Some(curves(line)),
            ContourFlangeChange::SetRightOf(on) => return Some(counted(on.len(), "curve")),
            ContourFlangeChange::SetSide(WidthSide::One) => "One side",
            ContourFlangeChange::SetSide(WidthSide::Symmetric) => "Symmetric",
            ContourFlangeChange::SetSide(WidthSide::Other) => "Other side",
            ContourFlangeChange::SetMode(mode) => operation(*mode),
            ContourFlangeChange::SetWidth(_)
            | ContourFlangeChange::SetThickness(_)
            | ContourFlangeChange::SetBendRadius(_) => return None,
        },
        ModelingChange::ConvertToSheet(change) => match change {
            ConvertToSheetChange::SetFace { face, .. } => {
                return Some(counted(usize::from(face.is_some()), "face"));
            }
            ConvertToSheetChange::SetBends(edges) => return Some(counted(edges.len(), "edge")),
            ConvertToSheetChange::SetBendRadius(_)
            | ConvertToSheetChange::SetGap(_)
            | ConvertToSheetChange::SetRelief(_) => return None,
        },
        ModelingChange::Thread(change) => match change {
            ThreadChange::SetFaces(faces) => return Some(counted(faces.len(), "face")),
            ThreadChange::SetKind(ThreadKind::Screw) => "Screw",
            ThreadChange::SetKind(ThreadKind::JarLid) => "Jar lid",
            ThreadChange::SetSize(Some(size)) => return Some(size.designation.clone()),
            ThreadChange::SetSize(None) => "None",
            ThreadChange::SetLength(ThreadLength::WholeFace) => "Whole face",
            ThreadChange::SetLength(ThreadLength::Distance { .. }) => "Distance",
            ThreadChange::SetLeftHanded(on) | ThreadChange::SetFlipped(on) => yes(*on),
            ThreadChange::SetDiameter(_) | ThreadChange::SetPitch(_) | ThreadChange::SetPlay(_) => {
                return None
            }
        },
        ModelingChange::Gear(change) => match change {
            GearChange::SetCenter(center) => match &**center {
                GearCenter::Origin => "Origin",
                GearCenter::Face(_) => "The center of a face",
                GearCenter::Edge(_) => "The center of a round edge",
                GearCenter::Point { sketch, .. } => {
                    return Some(format!("A point of {}", named(data, *sketch)));
                }
            },
            GearChange::SetNewBody(true) => "New body",
            GearChange::SetNewBody(false) => "Add",
            GearChange::SetType(GearType::Outside) => "Outside",
            GearChange::SetType(GearType::Ring) => "Ring",
            GearChange::SetType(GearType::Rack) => "Rack",
            GearChange::SetTeeth(_)
            | GearChange::SetBack(_)
            | GearChange::SetModule(_)
            | GearChange::SetWidth(_)
            | GearChange::SetPlay(_)
            | GearChange::SetTurn(_) => return None,
        },
        ModelingChange::Lid(change) => match change {
            LidChange::SetRim(rim) => return Some(counted(usize::from(rim.is_some()), "face")),
            LidChange::SetSnap(snap) => yes(*snap),
            LidChange::SetThickness(_)
            | LidChange::SetLipHeight(_)
            | LidChange::SetLipThickness(_)
            | LidChange::SetGap(_)
            | LidChange::SetSnapSize(_) => return None,
        },
        ModelingChange::ReferenceImage(change) => match change {
            ReferenceImageChange::SetPlane(p) => return Some(plane(data, p)),
            ReferenceImageChange::SetFlipped(flipped) => yes(*flipped),
            ReferenceImageChange::SetPlacement { .. }
            | ReferenceImageChange::MoveNumbers(_)
            | ReferenceImageChange::SetWidth(_)
            | ReferenceImageChange::SetOpacity(_) => return None,
        },
        ModelingChange::Combine(change) => match change {
            CombineChange::SetTools(tools) => return Some(counted_bodies(tools.len())),
            CombineChange::SetMode(CombineMode::Join) => "Add",
            CombineChange::SetMode(CombineMode::Cut) => "Subtract",
            CombineChange::SetMode(CombineMode::Intersect) => "Intersect",
            CombineChange::SetKeepTools(keep) => yes(*keep),
            CombineChange::SetTarget(_) | CombineChange::SetGap(_) => return None,
        },
        ModelingChange::Coil(change) => match change {
            CoilChange::SetSize(CoilSize::Pitch { .. }) => "Pitch",
            CoilChange::SetSize(CoilSize::Height { .. }) => "Height",
            CoilChange::SetSection(CoilSection::Circle) => "Circle",
            CoilChange::SetSection(CoilSection::Square) => "Square",
            CoilChange::SetSection(CoilSection::Sketch) => "Sketch",
            CoilChange::SetMode(mode) => operation(*mode),
            CoilChange::SetProfile(Some(profile)) => return Some(named(data, profile.sketch_id)),
            CoilChange::SetProfile(None) => "None",
            CoilChange::SetAxis(_)
            | CoilChange::SetDiameter(_)
            | CoilChange::SetRevolutions(_)
            | CoilChange::SetSectionSize(_) => return None,
        },
        ModelingChange::Rib(change) => match change {
            RibChange::SetCurve(line) => return Some(curves(line)),
            RibChange::SetFlipped(flipped) => yes(*flipped),
            RibChange::SetSide(RibSide::Both) => "Symmetric",
            RibChange::SetSide(RibSide::One) => "One side",
            RibChange::SetSide(RibSide::Other) => "Other side",
            RibChange::SetThickness(_) => return None,
        },
        ModelingChange::Draft(change) => match change {
            DraftFacesChange::SetFaces(faces) => return Some(counted(faces.len(), "face")),
            DraftFacesChange::SetNeutral(Some(p)) => return Some(plane(data, p)),
            DraftFacesChange::SetNeutral(None) => "None",
            DraftFacesChange::SetFlipped(flipped) => yes(*flipped),
            DraftFacesChange::SetAngle(_) => return None,
        },
        ModelingChange::DeleteFace(DeleteFaceChange::SetFaces(faces)) => {
            return Some(counted(faces.len(), "face"));
        }
        ModelingChange::OffsetFace(change) => match change {
            OffsetFaceChange::SetFaces(faces) => return Some(counted(faces.len(), "face")),
            OffsetFaceChange::SetOffset(_) => return None,
        },
        ModelingChange::Thicken(change) => match change {
            ThickenChange::SetFaces(faces) => return Some(counted(faces.len(), "face")),
            ThickenChange::SetThickness(thickness) if thickness.is_sign_negative() => "Inside",
            ThickenChange::SetThickness(_) => "Outside",
            ThickenChange::SetMode(mode) => operation(*mode),
        },
        ModelingChange::ToChamfer | ModelingChange::ToFillet => return None,
    };
    Some(text.into())
}

/// The other settings of a sketch have a field each, with a plain value.
fn sketch_text(data: &PersistentData, change: &SketchChange) -> Option<String> {
    if let SketchChange::SetPlane(p) | SketchChange::SetBase(p) = change {
        return Some(plane(data, p));
    }
    None
}

fn counted_bodies(count: usize) -> String {
    match count {
        1 => "1 body".into(),
        n => format!("{n} bodies"),
    }
}

fn curves(chain: &CurveChain) -> String {
    counted(chain.curves.len(), "curve")
}

fn fillet_text(change: &FilletChange) -> Option<String> {
    let text = match change {
        FilletChange::SetTarget(FilletTarget::WholeBody) => "Whole body",
        FilletChange::SetTarget(FilletTarget::Face(_)) => "The edges of a face",
        FilletChange::SetTarget(FilletTarget::Edges(edges))
        | FilletChange::SetEdgesOf { edges, .. } => return Some(counted(edges.len(), "edge")),
        FilletChange::SetEnd { end, .. } => yes(end.is_some()),
        FilletChange::SetRadius(_)
        | FilletChange::AddSet(_)
        | FilletChange::RemoveSet(_)
        | FilletChange::SetRadiusOf { .. }
        | FilletChange::SetEndRadius { .. } => return None,
    };
    Some(text.into())
}

fn chamfer_text(change: &ChamferChange) -> Option<String> {
    let of = |size: &SecondSize| match size {
        SecondSize::Distance(_) => "Two sizes",
        SecondSize::Angle(_) => "Size + angle",
    };
    let text = match change {
        ChamferChange::SetTarget(ChamferTarget::Edges(edges)) => {
            return Some(counted(edges.len(), "edge"));
        }
        ChamferChange::SetUneven(uneven) => uneven.as_ref().map_or("Equal", |u| of(&u.size)),
        ChamferChange::SetSecondSize(size) => of(size),
        ChamferChange::SetFlip(flip) => yes(*flip),
        ChamferChange::SetSides(_) | ChamferChange::SetDistance(_) => return None,
    };
    Some(text.into())
}

fn sweep_text(data: &PersistentData, change: &SweepChange) -> Option<String> {
    let text = match change {
        SweepChange::SetProfileSketch(id) | SweepChange::SetPathSketch(id) => {
            return Some(named(data, *id));
        }
        SweepChange::SetRegions(r) => return Some(regions(r)),
        SweepChange::SetPath(path) => return Some(counted(path.len(), "curve")),
        SweepChange::SetAlong(path) => return Some(counted(path.len(), "curve")),
        SweepChange::SetChain(chain) => yes(*chain),
        SweepChange::SetMode(mode) => operation(*mode),
        SweepChange::SetOrientation(SweepOrientation::Perpendicular) => "Perpendicular",
        SweepChange::SetOrientation(SweepOrientation::Parallel) => "Parallel",
        SweepChange::SetGuide(None) => "None",
        SweepChange::SetPart(None) => "The whole path",
        SweepChange::SetPart(Some(part)) => match part.length {
            PartLength::Distance(_) => "Distance",
            PartLength::Share(_) => "Percent",
        },
        SweepChange::SetRound(None) => "Sketch",
        SweepChange::SetRound(Some(RoundProfile { wall: None, .. })) => "Round",
        SweepChange::SetRound(Some(RoundProfile { wall: Some(_), .. })) => "Round, hollow",
        SweepChange::SetGuide(Some(_)) | SweepChange::SetTwist(_) | SweepChange::SetTaper(_) => {
            return None;
        }
    };
    Some(text.into())
}

fn hole_text(data: &PersistentData, change: &HoleChange) -> Option<String> {
    let text = match change {
        HoleChange::SetPlane(p) => return Some(plane(data, p)),
        HoleChange::SetCenters(centers) => return Some(counted(centers.len(), "center")),
        HoleChange::SetKind(HoleKind::Simple { .. }) => "Simple",
        HoleChange::SetKind(HoleKind::Counterbore { .. }) => "Counterbore",
        HoleChange::SetKind(HoleKind::Countersink { .. }) => "Countersink",
        HoleChange::SetKind(HoleKind::Hexagon { .. }) => "Hexagon",
        HoleChange::SetKind(HoleKind::DShaft { .. }) => "D shaft",
        HoleChange::SetExtent(e) => extent(e),
        HoleChange::SetPoints(None) => "Placed by hand",
        HoleChange::SetPoints(Some(points)) => {
            let count = counted(points.points.len(), "point");
            return Some(format!("{count} of {}", named(data, points.sketch)));
        }
        HoleChange::SetReferences(edges) => return Some(counted(edges.len(), "edge")),
        HoleChange::SetDrill(Some(drill)) if drill.both_ways => "Both ways",
        HoleChange::SetDrill(drill) => match drill.map(|drill| (drill.tip, drill.flipped)) {
            Some((HoleTip::Flat, false)) => "Flat",
            Some((HoleTip::Flat, true)) => "Flat, flipped",
            Some((HoleTip::Angle { .. }, false)) => "Pointed",
            Some((HoleTip::Angle { .. }, true)) => "Pointed, flipped",
            None => return None,
        },
        HoleChange::SetSize(Some(size)) => return Some(size.designation.clone()),
        HoleChange::SetThread(Some(thread)) => return Some(thread.to_string()),
        HoleChange::SetSize(None)
        | HoleChange::SetThread(None)
        | HoleChange::SetAlong(None)
        | HoleChange::SetCylinder(None)
        | HoleChange::SetConcentric(None) => "None",
        HoleChange::SetAlong(Some(_)) => "Picked",
        HoleChange::SetCylinder(Some(_)) => "Set",
        HoleChange::SetConcentric(Some(_)) => return None,
    };
    Some(text.into())
}

/// `expression` with the value it has in `data`, as `width / 2 = 360 mm`.
fn typed(data: &PersistentData, expression: &Expression, unit: Option<Unit>) -> String {
    let parameter = Parameter {
        id: Uuid::nil(),
        name: String::new(),
        expression: expression.clone(),
    };
    let scope = data.parameters();
    let value = value_in(&parameter, scope, unit, data.units());
    match value {
        Some(value) if expression::is_literal(&expression.text) => value,
        Some(value) => format!("{} = {value}", expression.text),
        None => expression.text.clone(),
    }
}

/// `value`, one a write of the field `target` stores, as its field shows it.
pub fn value_text(data: &PersistentData, target: &Value, value: &Value) -> Option<String> {
    if let Some(name) = target.get("parameter") {
        let expression: Expression = read(value)?;
        let parameter = Parameter {
            id: Uuid::nil(),
            name: name.as_str()?.to_string(),
            expression: expression.clone(),
        };
        let unit = data.parameter_reads(&[], None).unit(&parameter);
        return Some(typed(data, &expression, unit));
    }
    if flat_body_of_target(target).is_some() {
        return Some(match read::<Option<FlatPattern>>(value)? {
            Some(pattern) => format!("K factor {}", pattern.bend.k_factor()),
            None => "None".into(),
        });
    }
    let step = step(data, target);
    if let Some(input) = target.get("input") {
        let input: Input = read(input)?;
        let operation = step.map(|step| &step.operation);
        let input = operation.map_or(input, |operation| held_as(operation, input));
        let unit = operation.map_or_else(
            || match input {
                Input::Number(number) => number.unit(),
                _ => Unit::Millimeter,
            },
            |operation| input.unit(operation),
        );
        if let Some(number) = value.as_f64() {
            let shown = match (input, operation) {
                (Input::Dimension(id), Some(operation)) => shown_dimension(operation, id, number),
                _ => number,
            };
            return Some(with_unit(data.units(), unit, shown));
        }
        return Some(typed(data, &read(value)?, Some(unit)));
    }
    match target.get("field")?.as_str()? {
        "name" => value.as_str().map(str::to_string),
        "suppressed" => value.as_bool().map(|v| yes(v).into()),
        "sides" => value.as_u64().map(|sides| sides.to_string()),
        "radius" => {
            let diameter = value.as_f64()? * 2.0;
            Some(with_unit(data.units(), Unit::Millimeter, diameter))
        }
        "axis" => {
            let axis = match read(value)? {
                DistanceAxis::Aligned => "Aligned",
                DistanceAxis::Horizontal => "Horizontal",
                DistanceAxis::Vertical => "Vertical",
            };
            Some(axis.into())
        }
        "content" => value.as_str().map(|text| format!("\u{201c}{text}\u{201d}")),
        "font" => Some(read::<SketchFont>(value)?.name().into()),
        "align" => {
            let align = match read(value)? {
                TextAlign::Left => "Left",
                TextAlign::Center => "Center",
                TextAlign::Right => "Right",
            };
            Some(align.into())
        }
        "stands" => {
            let stands = match read(value)? {
                TextPlace::OnLine => "On it",
                TextPlace::Middle => "Middle",
                TextPlace::Under => "Under",
            };
            Some(stands.into())
        }
        "turned" => value.as_bool().map(|v| yes(v).into()),
        "units" => {
            let units: crate::expression::Units = read(value)?;
            Some(format!("{}, {}", units.length.name(), units.angle.name()))
        }
        _ => change_text(data, &read(value)?),
    }
}

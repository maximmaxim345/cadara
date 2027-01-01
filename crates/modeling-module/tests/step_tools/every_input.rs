//! Every input and switch of every kind of step writes its own field and nothing else.

use super::common::datums::{corner, face, lying_pin};
use super::common::fillets::{cube, edge_at, BACK, FRONT, LEFT};
use super::common::threads::walls;
use super::face_at;
use super::waiting::new_steps;
use modeling_module::body::Body;
use modeling_module::operation::chamfer::{SecondSize, Uneven};
use modeling_module::operation::coil::{Coil, CoilProfile, CoilSection};
use modeling_module::operation::combine::CombineMode;
use modeling_module::operation::contour_flange::WidthSide;
use modeling_module::operation::datum::DatumPlane;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, RegionSelection};
use modeling_module::operation::fillet::Fillet;
use modeling_module::operation::flange::{FlangePosition, Relief};
use modeling_module::operation::gear::{GearCenter, GearType};
use modeling_module::operation::hole::{Hole, HoleTip};
use modeling_module::operation::loft::LoftPoint;
use modeling_module::operation::move_body::{AlignPick, MoveBody};
use modeling_module::operation::pattern::{
    Axis, AxisRef, Pattern, PatternSource, SecondDirection, WorldAxis,
};
use modeling_module::operation::reference_image::ReferenceImage;
use modeling_module::operation::rib::RibSide;
use modeling_module::operation::scale::ScaleCenter;
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::sweep::{
    CurveChain, PartLength, PathCurve, PathEnd, Sweep, SweepGuide, SweepOrientation, SweepPart,
};
use modeling_module::operation::ModelingOperation as Op;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::snap::SnapGeometry;
use modeling_module::tool::chamfer::ChamferSwitch;
use modeling_module::tool::coil::{self, CoilInput, CoilSwitch, SizeKind};
use modeling_module::tool::combine::{self, CombineInput, CombineSwitch};
use modeling_module::tool::contour_flange::ContourFlangeSwitch;
use modeling_module::tool::convert_to_sheet::{self, ConvertInput};
use modeling_module::tool::datum::{self, DatumInput, DatumSwitch, DatumType};
use modeling_module::tool::draft::{DraftInput, DraftSwitch};
use modeling_module::tool::extrude::{self, ExtrudeInput};
use modeling_module::tool::fillet::{self, FilletInput};
use modeling_module::tool::flange::FlangeSwitch;
use modeling_module::tool::gear::{self, GearSwitch};
use modeling_module::tool::hole::{self, HoleInput, HoleSwitch};
use modeling_module::tool::inputs::{missing, StepInput, StepSwitch};
use modeling_module::tool::kind::{Only, Takes};
use modeling_module::tool::lid::LidSwitch;
use modeling_module::tool::loft::{self, LoftInput, LoftSwitch};
use modeling_module::tool::move_body::{self, MoveInput, MoveSwitch};
use modeling_module::tool::move_face::{MoveFaceInput, MoveFaceSwitch};
use modeling_module::tool::pattern::{self, PatternInput, PatternSwitch};
use modeling_module::tool::reference_image::ReferenceImageSwitch;
use modeling_module::tool::revolve::{self, ExtentKind, RevolveInput, RevolveSwitch};
use modeling_module::tool::rib::RibSwitch;
use modeling_module::tool::scale::{self, ScaleInput, ScaleSwitch};
use modeling_module::tool::sizes::Rounding;
use modeling_module::tool::split::SplitInput;
use modeling_module::tool::sweep::{self, SweepInput, SweepSwitch};
use modeling_module::tool::thicken::ThickenSwitch;
use modeling_module::tool::thread::ThreadSwitch;
use modeling_module::tool::StepDialog;
use modeling_module::topo::name::CapSide;
use serde_json::Value;
use uuid::Uuid;

const TOP: [f64; 3] = [5.0, 5.0, 10.0];
const UNDER: [f64; 3] = [5.0, 5.0, 0.0];
/// The set of a Fillet beside its first.
const SET: Uuid = Uuid::from_u128(77);

/// Where in the saved operation the two differ, as `Linear.direction.flip`.
fn differences(before: &Op, after: &Op) -> Vec<String> {
    fn walk(path: &str, before: &Value, after: &Value, found: &mut Vec<String>) {
        if before == after {
            return;
        }
        let (Value::Object(a), Value::Object(b)) = (before, after) else {
            found.push(path.into());
            return;
        };
        let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
        keys.sort();
        keys.dedup();
        for key in keys {
            let path = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            let of = |object: &serde_json::Map<String, Value>| {
                object.get(key).cloned().unwrap_or(Value::Null)
            };
            walk(&path, &of(a), &of(b), found);
        }
    }
    // The outer key names the kind.
    let inside = |operation: &Op| {
        let saved = serde_json::to_value(operation).expect("an operation is saved");
        let kinds = saved.as_object().expect("a kind and what it holds");
        kinds.values().next().expect("one kind").clone()
    };
    let mut found = Vec::new();
    walk("", &inside(before), &inside(after), &mut found);
    found
}

/// Checks that `before` and `after` differ, and only in `fields`.
fn assert_only(fields: &[&str], before: &Op, after: &Op, what: &str) {
    let found = differences(before, after);
    assert!(!found.is_empty(), "{what} changes nothing in {before:?}");
    for path in found {
        let is_in = |field: &&str| path == **field || path.starts_with(&format!("{field}."));
        assert!(fields.iter().any(is_in), "{what} changes {path}");
    }
}

/// Where the operation keeps `input`, with what is picked for that alone and goes along with it.
fn fields(input: StepInput) -> &'static [&'static str] {
    match input {
        StepInput::Extrude(ExtrudeInput::Profiles)
        | StepInput::Revolve(RevolveInput::Profiles)
        | StepInput::Sweep(SweepInput::Profiles) => &["regions"],
        StepInput::Extrude(ExtrudeInput::EndFace) | StepInput::Hole(HoleInput::EndFace) => {
            &["extent"]
        }
        StepInput::Revolve(RevolveInput::Axis)
        | StepInput::Coil(CoilInput::Axis)
        | StepInput::MoveFace(MoveFaceInput::Axis) => &["axis"],
        StepInput::Fillet(FilletInput::Edges) | StepInput::Chamfer(Only) => &["target"],
        StepInput::Fillet(FilletInput::SetEdges(_)) => &["more_sets"],
        StepInput::Hole(HoleInput::Centers) => &["centers", "references"],
        StepInput::Hole(HoleInput::References) => &["references"],
        StepInput::Pattern(PatternInput::Features | PatternInput::Bodies) => {
            &["Linear.source", "Circular.source", "Mirror.source"]
        }
        StepInput::Pattern(PatternInput::Direction) => &["Linear.direction"],
        StepInput::Pattern(PatternInput::SecondDirection) => &["Linear.second.direction"],
        StepInput::Pattern(PatternInput::Axis) => &["Circular.axis"],
        StepInput::Pattern(PatternInput::Plane) => &["Mirror.plane"],
        StepInput::Sweep(SweepInput::Path) => &["path_sketch", "path", "along"],
        StepInput::Sweep(SweepInput::GuideRail) => &["guide.rail"],
        StepInput::Loft(LoftInput::Sections) => &["sections", "points"],
        StepInput::Loft(LoftInput::Centerline) => &["centerline"],
        StepInput::Combine(CombineInput::Target) => &["target"],
        StepInput::Combine(CombineInput::Tools) => &["tools"],
        StepInput::Move(MoveInput::Body) => &["body"],
        StepInput::Move(MoveInput::From) => &["align.from", "align.flip"],
        StepInput::Move(MoveInput::To) => &["align.to", "align.flip"],
        StepInput::Scale(ScaleInput::Bodies) | StepInput::Split(SplitInput::Bodies) => &["bodies"],
        StepInput::Scale(ScaleInput::Vertex) | StepInput::Gear(Only) => &["center"],
        StepInput::Split(SplitInput::Splitter) => &["tool"],
        StepInput::Draft(DraftInput::Neutral) => &["neutral"],
        StepInput::Shell(Only)
        | StepInput::Thread(Only)
        | StepInput::Thicken(Only)
        | StepInput::OffsetFace(Only)
        | StepInput::DeleteFace(Only)
        | StepInput::Draft(DraftInput::Faces)
        | StepInput::MoveFace(MoveFaceInput::Faces) => &["faces"],
        StepInput::Rib(Only) | StepInput::ContourFlange(Only) => &["curve"],
        StepInput::Coil(CoilInput::Profiles) => &["profile"],
        StepInput::Lid(Only) => &["rim"],
        StepInput::Flange(Only) => &["edges"],
        StepInput::ConvertToSheet(ConvertInput::Face) => &["face", "bends"],
        StepInput::ConvertToSheet(ConvertInput::Edges) => &["bends"],
        StepInput::Datum(DatumInput::Plane) => &["base"],
        StepInput::Datum(DatumInput::Axis) => &[
            "kind.Angle.axis",
            "kind.LineAndPoint.line",
            "kind.Axis.Line.line",
            "kind.Point.Lines.first",
            "kind.Point.LineAndPlane.line",
        ],
        StepInput::Datum(DatumInput::SecondAxis) => &["kind.Point.Lines.second"],
        StepInput::Datum(DatumInput::SecondPlane) => {
            &["kind.Midway.second", "kind.Axis.Planes.second"]
        }
        StepInput::Datum(DatumInput::Points) => &["kind.Points.points", "kind.Axis.Points.points"],
        StepInput::Datum(DatumInput::Point) => &["kind.LineAndPoint.point", "kind.Point.At.point"],
        StepInput::Datum(DatumInput::Cylinder) => &["kind.Tangent.face"],
        StepInput::ReferenceImage(Only) => &["plane"],
    }
}

/// Whether Accept waits for `input`. The others are extras or always hold something.
const fn is_needed(input: StepInput) -> bool {
    !matches!(
        input,
        StepInput::Hole(HoleInput::References)
            | StepInput::Pattern(
                PatternInput::Direction
                    | PatternInput::SecondDirection
                    | PatternInput::Axis
                    | PatternInput::Plane
            )
            | StepInput::Loft(LoftInput::Centerline)
            | StepInput::ConvertToSheet(ConvertInput::Edges)
            | StepInput::Datum(DatumInput::Plane)
            | StepInput::Gear(Only)
            | StepInput::ReferenceImage(Only)
    )
}

/// The part the inputs are picked on.
struct Picks {
    part: PersistentData,
    model: BuiltModel,
    /// A part with a round face.
    round: BuiltModel,
    body: Body,
}

impl Picks {
    fn new() -> Self {
        let part = cube();
        let model = part.build();
        let body = model.bodies[0].clone();
        let round = lying_pin(4.0).build();
        Self {
            part,
            model,
            round,
            body,
        }
    }

    /// Picks something into `input` of `operation`, another thing than it starts with.
    fn fill(&self, input: StepInput, operation: &mut Op) {
        let model = &self.model;
        match input.takes() {
            Takes::Faces => {
                let faces = vec![face_at(&self.part, TOP), face_at(&self.part, UNDER)];
                input.take(operation, faces.clone());
                assert_eq!(input.held(operation), faces, "{input:?}");
            }
            Takes::Edges => {
                let edges = [FRONT, BACK].map(|at| edge_at(&self.part, at));
                input.take(operation, edges.to_vec());
                assert_eq!(input.held(operation), edges, "{input:?}");
            }
            Takes::Plane => {
                input.take_plane(operation, SketchPlane::Datum(Uuid::from_u128(9)), model);
            }
            Takes::Axis => {
                // One of them is what a cleared direction goes back to.
                let before = operation.clone();
                for axis in [WorldAxis::Z, WorldAxis::Y] {
                    if *operation == before {
                        input.take_axis(operation, AxisRef::World(axis), model);
                    }
                }
            }
            Takes::Other => self.fill_other(input, operation),
        }
    }

    /// Picks into an input that only the functions of its kind fill.
    fn fill_other(&self, input: StepInput, operation: &mut Op) {
        let sketch = Uuid::from_u128(1);
        let all = RegionSelection::All;
        let chain = CurveChain {
            sketch,
            curves: vec![Uuid::from_u128(100)],
        };
        let millimeters = Rounding::Millimeters;
        match (input, operation) {
            (StepInput::Extrude(_), Op::Extrude(e)) => extrude::take_regions(e, e.sketch_id, all),
            (StepInput::Revolve(_), Op::Revolve(r)) => revolve::take_regions(r, r.sketch_id, all),
            (StepInput::Sweep(SweepInput::Profiles), Op::Sweep(s)) => {
                sweep::take_regions(s, s.profile_sketch, all);
            }
            (StepInput::Sweep(SweepInput::Path), Op::Sweep(s)) => {
                let curve = chain.curves[0];
                s.set_path_curves(vec![PathCurve::Sketch { sketch, curve }]);
            }
            (StepInput::Sweep(SweepInput::GuideRail), Op::Sweep(s)) => {
                sweep::take_rail(s, chain);
            }
            (StepInput::Hole(HoleInput::Centers), Op::Hole(h)) => {
                let top = face_at(&self.part, TOP);
                hole::take_face_spot(h, top, [3.0, 4.0, 10.0], None, &self.model, millimeters);
            }
            (StepInput::Hole(HoleInput::References), Op::Hole(h)) => {
                let edges = [FRONT, LEFT].map(|at| edge_at(&self.part, at)).to_vec();
                let steps = self.part.steps();
                assert!(hole::take_references(
                    h,
                    edges,
                    &self.model,
                    steps,
                    millimeters
                ));
            }
            (StepInput::Pattern(PatternInput::Features), Op::Pattern(p)) => {
                pattern::take_features(p, vec![Uuid::from_u128(2)]);
            }
            (StepInput::Pattern(PatternInput::Bodies), Op::Pattern(p)) => {
                let PatternSource::Bodies { bodies, .. } = p.source_mut() else {
                    panic!("it copies bodies");
                };
                bodies.push(self.body.id.clone());
            }
            (StepInput::Loft(LoftInput::Sections), Op::Loft(l)) => {
                let point = LoftPoint {
                    sketch: Uuid::from_u128(3),
                    point: Uuid::from_u128(4),
                };
                loft::take_sections(l, &[sketch], vec![point]);
            }
            (StepInput::Loft(LoftInput::Centerline), Op::Loft(l)) => l.centerline = chain,
            (StepInput::Combine(CombineInput::Target), Op::Combine(c)) => {
                combine::take_target(c, self.body.id.clone(), &self.model);
            }
            (StepInput::Combine(CombineInput::Tools), Op::Combine(c)) => {
                c.tools.push(self.round.bodies[0].id.clone());
            }
            (StepInput::Move(MoveInput::Body), Op::Move(m)) => {
                move_body::take_body(m, &self.body);
            }
            (StepInput::Move(MoveInput::From), Op::Move(m)) => {
                let at = SnapGeometry::FaceCenter(face_at(&self.part, UNDER));
                let from = AlignPick::new(at, None, &self.model.names, &self.model.shape);
                move_body::take_from(m, from, &self.model);
            }
            (StepInput::Scale(ScaleInput::Bodies), Op::Scale(s)) => {
                s.bodies.push(self.body.id.clone());
            }
            (StepInput::Scale(ScaleInput::Vertex), Op::Scale(s)) => {
                scale::take_vertex(s, edge_at(&self.part, FRONT));
            }
            (StepInput::Split(_), Op::Split(s)) => s.bodies.push(self.body.id.clone()),
            (StepInput::Rib(_), Op::Rib(r)) => r.curve = chain,
            (StepInput::ContourFlange(_), Op::ContourFlange(f)) => f.curve = chain,
            (StepInput::Coil(_), Op::Coil(c)) => coil::take_regions(c, sketch, all),
            (StepInput::Gear(_), Op::Gear(g)) => {
                gear::take_center(g, GearCenter::Face(face_at(&self.part, TOP)));
            }
            (StepInput::Lid(_), Op::Lid(l)) => l.rim = Some(face_at(&self.part, TOP)),
            (StepInput::ConvertToSheet(_), Op::ConvertToSheet(c)) => {
                convert_to_sheet::take_face(c, face_at(&self.part, TOP));
            }
            (StepInput::Datum(DatumInput::Cylinder), Op::Datum(d)) => {
                datum::take_cylinder(d, walls(&self.round, true).remove(0));
            }
            (StepInput::Datum(_), Op::Datum(d)) => {
                let corners = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]];
                let points = corners.map(|at| corner(&self.model, at));
                let needed = d.kind.points_needed();
                datum::take_points(d, &points[..needed], &self.model);
            }
            (input, operation) => panic!("say how {input:?} of {operation:?} is filled"),
        }
    }
}

/// Every kind in the forms that have other inputs, and whether To face waits for its pick.
fn forms() -> Vec<(Op, bool)> {
    let mut forms: Vec<(Op, bool)> = new_steps()
        .into_iter()
        .map(|(op, ..)| (op, false))
        .collect();
    let through = Extrude {
        extent: ExtrudeExtent::ThroughAll,
        ..Extrude::default()
    };
    let mut drilled = Hole::new(5.0);
    drilled.extent = ExtrudeExtent::ThroughAll;
    forms.extend([(Op::Extrude(through), true), (Op::Hole(drilled), true)]);

    let mut two_radii = Fillet::default();
    let one = two_radii.clone();
    fillet::add_set(&mut two_radii, SET, &one);
    let mut grid = pattern::along(PatternSource::default(), WorldAxis::X, 2, 5.0);
    let Pattern::Linear { second, .. } = &mut grid else {
        panic!("it runs along an axis");
    };
    *second = Some(SecondDirection {
        direction: Axis::world(WorldAxis::Y),
        count: 2,
        spacing: 5.0,
    });
    forms.extend([Op::Fillet(two_radii), Op::Pattern(grid)].map(|op| (op, false)));
    let datums = [
        DatumType::Offset,
        DatumType::Angle,
        DatumType::Midway,
        DatumType::Points,
        DatumType::EdgeAndPoint,
        DatumType::Tangent,
        DatumType::AxisAlong,
        DatumType::AxisPoints,
        DatumType::AxisPlanes,
        DatumType::PointAt,
        DatumType::PointLines,
        DatumType::PointLineAndPlane,
    ];
    forms.extend(datums.map(|kind| (Op::Datum(datum_of(kind)), false)));
    forms.push((Op::ReferenceImage(picture()), false));
    forms
}

fn datum_of(kind: DatumType) -> DatumPlane {
    DatumPlane {
        kind: kind.start(),
        ..DatumPlane::default()
    }
}

fn picture() -> ReferenceImage {
    ReferenceImage {
        image: project::AttachmentId::of(&[]),
        pixels: [1, 1],
        plane: SketchPlane::default(),
        center: [0.0; 2],
        rotation_deg: 0.0,
        width: 1.0,
        flipped: false,
        opacity: ReferenceImage::DEFAULT_OPACITY,
    }
}

#[test]
fn every_input_fills_and_empties_its_own_field() {
    let picks = Picks::new();
    for (form, end_face_pending) in forms() {
        let dialog = StepDialog {
            end_face_pending,
            ..StepDialog::default()
        };
        let mut full = form.clone();
        let inputs = StepInput::of(&form, end_face_pending);
        assert!(!inputs.is_empty(), "{form:?}");
        for input in &inputs {
            input.clear(&mut full);
            picks.fill(*input, &mut full);
        }
        assert_eq!(missing(&full, &dialog), None, "{full:?}");
        for input in inputs {
            let what = format!("{input:?}");
            let mut empty = full.clone();
            input.clear(&mut empty);
            assert_only(fields(input), &full, &empty, &format!("emptying {what}"));
            let waits = is_needed(input).then_some(input);
            assert_eq!(missing(&empty, &dialog), waits, "{empty:?}");
            if let Some(kind) = input.lists() {
                assert_eq!(input.held(&empty), [], "{what} as {kind:?}");
            }

            let mut filled = empty.clone();
            picks.fill(input, &mut filled);
            assert_only(fields(input), &empty, &filled, &format!("filling {what}"));
            input.clear(&mut filled);
            assert_eq!(filled, empty, "{what}");
        }
    }
}

/// Where the operation keeps what `switch` sets.
fn switched(switch: &StepSwitch) -> &'static [&'static str] {
    match switch {
        StepSwitch::Extrude(never)
        | StepSwitch::Fillet(never)
        | StepSwitch::Shell(never)
        | StepSwitch::Split(never)
        | StepSwitch::OffsetFace(never)
        | StepSwitch::DeleteFace(never)
        | StepSwitch::ConvertToSheet(never) => match *never {},
        StepSwitch::Revolve(RevolveSwitch::Flipped(_))
        | StepSwitch::Coil(CoilSwitch::Flipped(_))
        | StepSwitch::MoveFace(MoveFaceSwitch::Flipped(_)) => &["axis.flip"],
        StepSwitch::Revolve(RevolveSwitch::Extent(_)) | StepSwitch::Hole(HoleSwitch::Extent(_)) => {
            &["extent"]
        }
        StepSwitch::Chamfer(ChamferSwitch::Flipped(_)) => &["uneven.flip"],
        StepSwitch::Hole(HoleSwitch::Flipped(_)) => &["drill.flipped"],
        StepSwitch::Hole(HoleSwitch::Tip(_)) => &["drill.tip"],
        StepSwitch::Pattern(PatternSwitch::Flipped(_)) => {
            &["Linear.direction.flip", "Circular.axis.flip"]
        }
        StepSwitch::Pattern(PatternSwitch::SecondFlipped(_)) => &["Linear.second.direction.flip"],
        StepSwitch::Pattern(PatternSwitch::NewBody(_)) => &["Mirror.source.Bodies.new_body"],
        StepSwitch::Sweep(SweepSwitch::Orientation(_)) => &["orientation"],
        StepSwitch::Sweep(SweepSwitch::Chain(_)) => &["chain"],
        StepSwitch::Sweep(SweepSwitch::Guided(_)) => &["guide"],
        StepSwitch::Sweep(SweepSwitch::GuideScales(_)) => &["guide.scale"],
        StepSwitch::Sweep(SweepSwitch::Part(_)) => &["part"],
        StepSwitch::Sweep(SweepSwitch::Flipped(_)) => &["part.flipped"],
        StepSwitch::Sweep(SweepSwitch::StartsAt(_)) => &["part.start"],
        StepSwitch::Loft(LoftSwitch::Closed(_)) => &["closed"],
        StepSwitch::Loft(LoftSwitch::Tangent(CapSide::Start, _)) => &["start"],
        StepSwitch::Loft(LoftSwitch::Tangent(CapSide::End, _)) => &["end"],
        StepSwitch::Combine(CombineSwitch::Mode(_)) => &["mode"],
        StepSwitch::Combine(CombineSwitch::KeepTools(_)) => &["keep_tools"],
        StepSwitch::Move(MoveSwitch::Aligned(_)) => &["align"],
        StepSwitch::Move(MoveSwitch::Flipped(_)) => &["align.flip"],
        StepSwitch::Scale(ScaleSwitch::About(_)) => &["center"],
        StepSwitch::Draft(DraftSwitch::Flipped(_))
        | StepSwitch::Rib(RibSwitch::Flipped(_))
        | StepSwitch::Thread(ThreadSwitch::Flipped(_))
        | StepSwitch::ReferenceImage(ReferenceImageSwitch::Flipped(_)) => &["flipped"],
        StepSwitch::Rib(RibSwitch::Side(_))
        | StepSwitch::ContourFlange(ContourFlangeSwitch::Side(_)) => &["side"],
        StepSwitch::Coil(CoilSwitch::SizeBy(_)) => &["size"],
        StepSwitch::Gear(GearSwitch::Type(_)) => &["kind"],
        StepSwitch::Thread(ThreadSwitch::LeftHanded(_)) => &["left_handed"],
        StepSwitch::Lid(LidSwitch::Snap(_)) => &["snap"],
        StepSwitch::Thicken(ThickenSwitch::Inside(_)) => &["thickness"],
        StepSwitch::Flange(FlangeSwitch::Position(_)) => &["position"],
        StepSwitch::Flange(FlangeSwitch::Relief(_)) => &["relief"],
        StepSwitch::ContourFlange(ContourFlangeSwitch::LiesRight(_)) => &["right_of"],
        StepSwitch::Datum(DatumSwitch::Flipped(_)) => &[
            "kind.Points.flip",
            "kind.Tangent.flip",
            "kind.Axis.Points.flip",
            "kind.Axis.Planes.flip",
        ],
        StepSwitch::Datum(DatumSwitch::AxisFlipped(_)) => &[
            "kind.Angle.axis.flip",
            "kind.LineAndPoint.line.flip",
            "kind.Axis.Line.line.flip",
            "kind.Point.Lines.first.flip",
            "kind.Point.LineAndPlane.line.flip",
        ],
    }
}

/// Every switch, set to another value than a step with its inputs filled has.
fn switches() -> Vec<StepSwitch> {
    use StepSwitch as S;
    let part = SweepPart {
        length: PartLength::Share(20.0),
        flipped: false,
        start: None,
    };
    let end = PathEnd {
        curve: Uuid::from_u128(100),
        last: true,
    };
    vec![
        S::Revolve(RevolveSwitch::Flipped(true)),
        S::Revolve(RevolveSwitch::Extent(ExtentKind::Symmetric)),
        S::Chamfer(ChamferSwitch::Flipped(true)),
        S::Hole(HoleSwitch::Flipped(true)),
        S::Hole(HoleSwitch::Tip(HoleTip::Flat)),
        S::Hole(HoleSwitch::Extent(ExtrudeExtent::Blind { depth: 3.0 })),
        S::Pattern(PatternSwitch::Flipped(true)),
        S::Pattern(PatternSwitch::SecondFlipped(true)),
        S::Pattern(PatternSwitch::NewBody(true)),
        S::Sweep(SweepSwitch::Orientation(SweepOrientation::Parallel)),
        S::Sweep(SweepSwitch::Chain(false)),
        S::Sweep(SweepSwitch::Guided(false)),
        S::Sweep(SweepSwitch::GuideScales(!SweepGuide::default().scale)),
        S::Sweep(SweepSwitch::Part(Some(part))),
        S::Sweep(SweepSwitch::Flipped(true)),
        S::Sweep(SweepSwitch::StartsAt(end)),
        S::Loft(LoftSwitch::Closed(true)),
        S::Loft(LoftSwitch::Tangent(CapSide::Start, true)),
        S::Loft(LoftSwitch::Tangent(CapSide::End, true)),
        S::Combine(CombineSwitch::Mode(CombineMode::Cut)),
        S::Combine(CombineSwitch::KeepTools(true)),
        S::Move(MoveSwitch::Aligned(true)),
        S::Move(MoveSwitch::Flipped(true)),
        S::Scale(ScaleSwitch::About(ScaleCenter::Origin)),
        S::Draft(DraftSwitch::Flipped(true)),
        S::Rib(RibSwitch::Flipped(true)),
        S::Rib(RibSwitch::Side(RibSide::One)),
        S::Coil(CoilSwitch::Flipped(true)),
        S::Coil(CoilSwitch::SizeBy(SizeKind::Height)),
        S::Gear(GearSwitch::Type(GearType::Rack)),
        S::Thread(ThreadSwitch::Flipped(true)),
        S::Thread(ThreadSwitch::LeftHanded(true)),
        S::Lid(LidSwitch::Snap(true)),
        S::Thicken(ThickenSwitch::Inside(true)),
        S::Flange(FlangeSwitch::Position(FlangePosition::Flush)),
        S::Flange(FlangeSwitch::Relief(Relief::None)),
        S::ContourFlange(ContourFlangeSwitch::LiesRight(true)),
        S::ContourFlange(ContourFlangeSwitch::Side(WidthSide::Symmetric)),
        S::MoveFace(MoveFaceSwitch::Flipped(true)),
        S::Datum(DatumSwitch::Flipped(true)),
        S::Datum(DatumSwitch::AxisFlipped(true)),
        S::ReferenceImage(ReferenceImageSwitch::Flipped(true)),
    ]
}

/// A switch changes its field in the steps that have it and leaves every other one alone.
#[test]
fn every_switch_sets_its_own_field_and_sets_it_once() {
    let picks = Picks::new();
    let mut steps: Vec<Op> = Vec::new();
    for (form, end_face_pending) in forms() {
        let mut full = form;
        for input in StepInput::of(&full, end_face_pending) {
            picks.fill(input, &mut full);
        }
        match &mut full {
            Op::Chamfer(chamfer) => {
                chamfer.uneven = Some(Box::new(Uneven {
                    size: SecondSize::Distance(1.0),
                    sides: Vec::new(),
                    flip: false,
                }));
            }
            Op::Sweep(sweep) if sweep.guide.is_some() => {
                sweep.part = Some(SweepPart {
                    length: PartLength::Distance(5.0),
                    flipped: false,
                    start: None,
                });
            }
            _ => {}
        }
        steps.push(full);
    }
    for switch in switches() {
        let mut sets = 0;
        for step in &steps {
            let mut set = step.clone();
            switch.clone().set(&mut set);
            if set == *step {
                continue;
            }
            sets += 1;
            assert_only(switched(&switch), step, &set, &format!("{switch:?}"));
            let once = set.clone();
            switch.clone().set(&mut set);
            assert_eq!(set, once, "{switch:?} is not a toggle");
        }
        assert!(sets > 0, "no step has {switch:?}");
    }
}

#[test]
fn a_new_coil_follows_its_section_and_a_typed_one_keeps_its_numbers() {
    let profile = CoilProfile {
        sketch_id: Uuid::from_u128(1),
        regions: RegionSelection::All,
    };
    let mut typed = Coil {
        profile: Some(profile),
        ..Coil::default()
    };
    let before = typed.clone();
    coil::set_section(&mut typed, CoilSection::Sketch, None);
    assert_eq!(typed.section, CoilSection::Sketch);
    typed.section = before.section;
    assert_eq!(typed, before);

    typed.set_pitch(77.0);
    coil::reset_pitch(&mut typed, Rounding::Millimeters);
    assert_eq!(typed, before);
}

#[test]
fn a_picked_plane_goes_to_the_plane_it_was_picked_for() {
    let picks = Picks::new();
    let mut between = datum_of(DatumType::Midway);
    let top = face(&picks.model, TOP);
    datum::take_plane(&mut between, DatumInput::SecondPlane, top.clone());
    assert_eq!(between.base, SketchPlane::World(Plane::XY));
    datum::take_plane(
        &mut between,
        DatumInput::Plane,
        SketchPlane::World(Plane::XZ),
    );
    assert_eq!(between.kind.second_plane(), Some(&top));
}

#[test]
fn an_align_and_a_guide_are_set_once() {
    let mut moved = MoveBody::default();
    assert!(move_body::set_aligned(&mut moved, true));
    let mut swept = Sweep::default();
    sweep::set_guided(&mut swept, true);
    let guide = swept.guide.as_mut().expect("it has a guide");
    guide.rail.curves.push(Uuid::from_u128(5));
    let held = swept.clone();
    sweep::set_guided(&mut swept, true);
    assert_eq!(swept, held, "the picked rail stays");
    sweep::set_guided(&mut swept, false);
    assert_eq!(swept, Sweep::default());
}

#[test]
fn a_guide_rail_scales_from_the_profile_once_it_is_picked_again() {
    let rail = |curves: &[u128]| CurveChain {
        sketch: Uuid::from_u128(1),
        curves: curves.iter().copied().map(Uuid::from_u128).collect(),
    };
    let guided = |guide| Sweep {
        guide: Some(guide),
        ..Sweep::default()
    };
    let from_profile = |s: &Sweep| {
        s.guide
            .as_ref()
            .expect("it has a guide")
            .scales_from_profile
    };
    let saved = guided(SweepGuide {
        rail: rail(&[5, 6]),
        scale: true,
        ..SweepGuide::default()
    });

    let mut kept = saved.clone();
    sweep::take_rail(&mut kept, rail(&[5, 6]));
    assert_eq!(kept, saved);
    sweep::take_rail(&mut kept, rail(&[5]));
    assert!(!from_profile(&kept), "a curve taken off is no new pick");
    sweep::take_rail(&mut kept, rail(&[5, 7]));
    assert!(from_profile(&kept));

    let mut again = saved.clone();
    sweep::take_rail(&mut again, CurveChain::default());
    sweep::take_rail(&mut again, rail(&[5, 6]));
    assert!(from_profile(&again));

    let mut switched = Op::Sweep(saved.clone());
    let mut scales = |on| {
        StepSwitch::Sweep(SweepSwitch::GuideScales(on)).set(&mut switched);
        switched.clone()
    };
    assert_eq!(scales(true), Op::Sweep(saved));
    scales(false);
    assert!(matches!(scales(true), Op::Sweep(s) if from_profile(&s)));

    let mut new = Sweep::default();
    sweep::set_guided(&mut new, true);
    assert!(from_profile(&new));
}

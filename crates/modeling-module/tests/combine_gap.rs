// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;
use common::{add, rect_sketch};
use modeling_module::body::BodyId;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::inputs::ProjectInputs;
use modeling_module::number::{Input, Number};
use modeling_module::operation::combine::{Combine, CombineChange, CombineMode};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::import::Import;
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData, Step};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{CombineError, FilletError, Length, WalkError};
use modeling_module::topo::name::{SubshapeKind, TopoName};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::geom::{Direction, Point, Transformation, Vector};
use occara::shape::{AddableToWire, Edge, Shape, Wire};
use occara::step::{Content, Product};
use std::cell::Cell;
use std::f64::consts::PI;
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

const COMBINE: u128 = 20;

/// A box from `min` to `max` on XY extruded `depth` up as a new body, built from steps `base` and `base + 1`.
fn block(pd: &mut PersistentData, base: u128, min: (f64, f64), max: (f64, f64), depth: f64) {
    add(
        pd,
        base,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            base * 100,
            min,
            max,
        )),
    );
    add(
        pd,
        base + 1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(base),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(ExtrudeMode::NewBody),
            regions: RegionSelection::All,
            ..Extrude::default()
        }),
    );
}

/// The id of the body of `built` whose lowest corner lies at `x`, `y`.
fn body_at(built: &BuiltModel, x: f64, y: f64) -> BodyId {
    built
        .bodies
        .iter()
        .find(|b| {
            b.shape
                .bounding_box()
                .is_some_and(|(min, _)| (min[0] - x).abs() < 1e-3 && (min[1] - y).abs() < 1e-3)
        })
        .expect("a body starts there")
        .id
        .clone()
}

fn volume_of(built: &BuiltModel, id: &BodyId) -> f64 {
    built
        .bodies
        .iter()
        .find(|b| b.id == *id)
        .expect("the body stays")
        .shape
        .volume()
}

/// A 10 mm cube at the origin, with a tool through it from (2, 2) to (4, 4) and one from (6, 5) to (8, 8), both 12 mm tall.
fn cube_and_tools() -> (PersistentData, BodyId, [BodyId; 2]) {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (10.0, 10.0), 10.0);
    block(&mut pd, 3, (2.0, 2.0), (4.0, 4.0), 12.0);
    block(&mut pd, 5, (6.0, 5.0), (8.0, 8.0), 12.0);
    let built = pd.build();
    let tools = [body_at(&built, 2.0, 2.0), body_at(&built, 6.0, 5.0)];
    let target = body_at(&built, 0.0, 0.0);
    (pd, target, tools)
}

fn cut(target: &BodyId, tools: &[BodyId], gap: f64) -> Combine {
    Combine {
        target: Some(target.clone()),
        tools: tools.to_vec(),
        mode: CombineMode::Cut,
        keep_tools: true,
        gap,
    }
}

fn change(pd: &mut PersistentData, change: CombineChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(COMBINE),
        change: ModelingChange::Combine(change),
    });
}

/// The names of the faces and edges of `built`, sorted.
fn names(built: &BuiltModel) -> Vec<TopoName> {
    let mut names: Vec<TopoName> = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
        .map(|sub| {
            built
                .names
                .name_of(&sub)
                .expect("every subshape is named")
                .clone()
        })
        .collect();
    names.sort();
    names
}

fn combine_errors(built: &BuiltModel) -> Vec<CombineError> {
    built
        .errors
        .iter()
        .map(|e| match &e.error {
            WalkError::Combine(error) => error.clone(),
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_box_leaves_a_box_with_the_gap_on_every_side() {
    let (mut pd, target, tools) = cube_and_tools();
    add(
        &mut pd,
        COMBINE,
        ModelingOperation::Combine(cut(&target, &tools[..1], 0.2)),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let left = volume_of(&built, &target);
    // The tool starts on the bottom face and passes the top one, so the hole goes through: 2 + 2 * 0.2 wide.
    assert!(
        (left - 2.4f64.mul_add(-24.0, 1000.0)).abs() < 1e-6,
        "{left}"
    );
    let hole = built
        .bodies
        .iter()
        .find(|b| b.id == target)
        .expect("the target stays");
    assert_eq!(hole.shape.faces().count(), 10);
    assert!((volume_of(&built, &tools[0]) - 48.0).abs() < 1e-9);
}

#[test]
fn a_gap_of_zero_is_not_saved_and_builds_as_before() {
    let (pd, target, tools) = cube_and_tools();
    let with = |gap: f64| {
        let mut pd = pd.clone();
        add(
            &mut pd,
            COMBINE,
            ModelingOperation::Combine(cut(&target, &tools, gap)),
        );
        pd
    };
    let saved = serde_json::to_value(cut(&target, &tools, 0.0)).expect("a Combine serializes");
    assert!(saved.get("gap").is_none(), "{saved}");
    let read: Combine = serde_json::from_value(saved).expect("a Combine without a gap loads");
    assert_eq!(read, cut(&target, &tools, 0.0));
    let saved = serde_json::to_value(cut(&target, &tools, 0.2)).expect("a Combine serializes");
    let read: Combine = serde_json::from_value(saved).expect("a Combine with a gap loads");
    assert_eq!(read, cut(&target, &tools, 0.2));

    let mut back = with(0.2);
    change(&mut back, CombineChange::SetGap(0.0));
    let (never, back) = (with(0.0).build(), back.build());
    assert_eq!(names(&never), names(&back));
    assert!((volume_of(&never, &target) - (1000.0 - 40.0 - 60.0)).abs() < 1e-6);
    assert!((volume_of(&back, &target) - volume_of(&never, &target)).abs() < 1e-9);
}

#[test]
fn every_tool_grows_whatever_the_order_and_keeps_its_names() {
    let (pd, target, tools) = cube_and_tools();
    let with = |tools: &[BodyId], keep_tools: bool, gap: f64| {
        let mut pd = pd.clone();
        add(
            &mut pd,
            COMBINE,
            ModelingOperation::Combine(Combine {
                keep_tools,
                ..cut(&target, tools, gap)
            }),
        );
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        built
    };
    let swapped = [tools[1].clone(), tools[0].clone()];
    for keep_tools in [true, false] {
        let built = with(&tools, keep_tools, 0.2);
        let left = volume_of(&built, &target);
        assert!(
            (left - (1000.0 - 10.0 * (2.4 * 2.4 + 2.4 * 3.4))).abs() < 1e-6,
            "{left}"
        );
        let expected = names(&built);
        assert_eq!(names(&with(&swapped, keep_tools, 0.2)), expected);
        assert_eq!(names(&with(&tools, keep_tools, 0.4)), expected);
        // Without a gap the tools end in the target's bottom face, so its edges there are the tools' own.
        let faces = |names: Vec<TopoName>| -> Vec<TopoName> {
            names
                .into_iter()
                .filter(|name| name.kind == SubshapeKind::Face)
                .collect()
        };
        assert_eq!(
            faces(names(&with(&tools, keep_tools, 0.0))),
            faces(expected)
        );
    }
}

#[test]
fn a_fillet_on_an_edge_of_the_cut_survives_a_change_of_the_gap() {
    fillet_follows_the_rim_at(10.0, false);
}

#[test]
fn a_fillet_on_the_rim_where_the_tool_ended_flush_survives_a_gap_and_its_removal() {
    // The tools start in the bottom face of the cube, which a gap moves them out of.
    fillet_follows_the_rim_at(0.0, true);
}

/// Rounds the edge of the first hole at `height`, then sets gaps and removes them again. With `repaired` a gap
/// makes the fillet find its edge by the faces beside it and say so.
fn fillet_follows_the_rim_at(height: f64, repaired: bool) {
    let (mut pd, target, tools) = cube_and_tools();
    add(
        &mut pd,
        COMBINE,
        ModelingOperation::Combine(cut(&target, &tools[..1], 0.0)),
    );
    let built = pd.build();
    let rim = built
        .bodies
        .iter()
        .find(|b| b.id == target)
        .expect("the target stays")
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            let at = NameRegistry::fingerprint(e).centroid;
            [3.0, 2.0, height]
                .iter()
                .zip(at)
                .all(|(a, b)| (a - b).abs() < 1e-6)
        })
        .expect("the hole has a rim");
    add(
        &mut pd,
        COMBINE + 1,
        ModelingOperation::Fillet(Fillet {
            radius: 0.5,
            // Like a pick in the app, which knows the faces beside the edge.
            target: FilletTarget::Edges(vec![built
                .names
                .reference(&rim, &built.shape)
                .expect("named")]),
        }),
    );
    // What a quarter round of the radius takes along one side of the hole, without its ends.
    let round = 0.25 * (1.0 - PI / 4.0);
    for gap in [0.0, 0.2, 0.0, 0.1, 0.4, 1.0, 0.0] {
        change(&mut pd, CombineChange::SetGap(gap));
        let built = pd.build();
        assert!(built.errors.is_empty(), "{gap}: {:?}", built.errors);
        let warnings: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
        if repaired && gap > 0.0 {
            assert_eq!(
                warnings,
                ["A pick was repaired from its neighbors, check it."],
                "{gap}"
            );
        } else {
            assert_eq!(warnings, [""; 0], "{gap}");
        }
        let side = 2.0f64.mul_add(gap, 2.0);
        let rounded = 10.0f64.mul_add(-side.powi(2), 1000.0) - volume_of(&built, &target);
        assert!(
            (rounded - round * side).abs() < 1e-6,
            "{gap}: the fillet took {rounded} from an edge of {side}"
        );
    }
}

#[test]
fn join_and_intersect_read_no_gap() {
    let (pd, target, tools) = cube_and_tools();
    for mode in [CombineMode::Join, CombineMode::Intersect] {
        let with = |gap: f64| {
            let mut pd = pd.clone();
            add(
                &mut pd,
                COMBINE,
                ModelingOperation::Combine(Combine {
                    mode,
                    ..cut(&target, &tools[..1], gap)
                }),
            );
            let built = pd.build();
            assert!(built.errors.is_empty(), "{:?}", built.errors);
            (names(&built), volume_of(&built, &target))
        };
        assert_eq!(with(0.4), with(0.0));
    }
}

#[test]
fn leaving_cut_drops_the_expression_of_the_gap_and_keeps_its_value() {
    let (mut pd, target, tools) = cube_and_tools();
    add(
        &mut pd,
        COMBINE,
        ModelingOperation::Combine(cut(&target, &tools[..1], 0.2)),
    );
    let input = Input::Number(Number::Gap);
    let expression = Expression::new("play", Units::default());
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "play", "0.4",
    )));
    pd.apply(ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(COMBINE),
        input,
        expression: Some(expression),
        settled: None,
    });
    let left = volume_of(&pd.build(), &target);
    assert!(
        (left - 2.8f64.mul_add(-28.0, 1000.0)).abs() < 1e-6,
        "{left}"
    );
    let step = |pd: &PersistentData| {
        pd.steps()
            .iter()
            .find(|s| s.id == Uuid::from_u128(COMBINE))
            .expect("the Combine stays")
            .clone()
    };
    assert_eq!(step(&pd).expressions.len(), 1);
    change(&mut pd, CombineChange::SetMode(CombineMode::Join));
    assert!(step(&pd).expressions.is_empty());
    change(&mut pd, CombineChange::SetMode(CombineMode::Cut));
    assert!(matches!(
        &step(&pd).operation,
        ModelingOperation::Combine(c) if c.gap == 0.2
    ));
}

#[test]
fn the_preview_removes_what_the_grown_tool_takes() {
    let (pd, target, tools) = cube_and_tools();
    let built = pd.build_session(&SessionData {
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(COMBINE),
                name: String::new(),
                operation: ModelingOperation::Combine(cut(&target, &tools[..1], 0.4)),
                part_number: None,
                expressions: vec![],
                suppressed: false,
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    });
    let preview = built.preview.expect("the session previews its draft");
    let removed: f64 = preview.removed.iter().map(Shape::volume).sum();
    assert!((removed - 2.8 * 28.0).abs() < 1e-6, "{removed}");
    assert!(preview.added.is_empty());
}

/// A project with one file and a clock that moves by `per_read` on each read and else stands still.
struct File {
    file: Arc<project::Attachment>,
    started: Instant,
    per_read: Duration,
    reads: Cell<u32>,
}

impl ProjectInputs for File {
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        Some(Arc::clone(&self.file))
    }

    fn now(&self) -> Instant {
        self.reads.set(self.reads.get() + 1);
        self.started + self.per_read * self.reads.get()
    }
}

/// A 60 mm cube around the origin cut by `tool`, both imported, with the volume the cut took.
/// The clock stands still, so a busy machine still gets every cause explained.
fn cut_out(tool: &Shape, gap: f64) -> (BuiltModel, BodyId, f64) {
    cut_out_in(tool, gap, Duration::ZERO)
}

/// Like [`cut_out`], with a clock that moves by `per_read` on each read.
fn cut_out_in(tool: &Shape, gap: f64, per_read: Duration) -> (BuiltModel, BodyId, f64) {
    let (pd, inputs, target, tool) = to_cut_out(tool, gap, per_read);
    let built = pd.build_with(&inputs);
    let taken = 60.0f64.powi(3) - volume_of(&built, &target);
    (built, tool, taken)
}

/// The model of [`cut_out_in`] with the files it reads, its target and its tool.
fn to_cut_out(
    tool: &Shape,
    gap: f64,
    per_read: Duration,
) -> (PersistentData, File, BodyId, BodyId) {
    const NOWHERE: occara::step::Location = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    let part = |name: &str, shape: &Shape| Product {
        name: name.into(),
        content: Content::Part(shape.clone()),
    };
    let file = occara::step::write(&Product {
        name: "Bodies".into(),
        content: Content::Assembly(vec![
            (NOWHERE, part("Target", &cuboid([-30.0; 3], [30.0; 3]))),
            (NOWHERE, part("Tool", tool)),
        ]),
    })
    .expect("the bodies export");
    let reg = project::ModuleRegistry::new();
    let mut project = project::Project::new();
    let mut cb = project::ChangeBuilder::from(&project);
    let attachment = cb.add_attachment(file);
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let inputs = File {
        file: Arc::clone(view.attachment(attachment).unwrap()),
        started: Instant::now(),
        per_read,
        reads: Cell::new(0),
    };
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Import(Import {
            attachment,
            file_name: "bodies.step".into(),
        }),
    );
    let built = pd.build_with(&inputs);
    let id = |label: &str| {
        built
            .bodies
            .iter()
            .find(|b| b.label.as_deref() == Some(label))
            .expect("the file holds the body")
            .id
            .clone()
    };
    let (target, tool) = (id("Target"), id("Tool"));
    add(
        &mut pd,
        COMBINE,
        ModelingOperation::Combine(cut(&target, std::slice::from_ref(&tool), gap)),
    );
    (pd, inputs, target, tool)
}

fn cuboid(min: [f64; 3], max: [f64; 3]) -> Shape {
    let at = |x, y| Point::new(x, y, min[2]);
    let corners = [
        at(min[0], min[1]),
        at(max[0], min[1]),
        at(max[0], max[1]),
        at(min[0], max[1]),
    ];
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as &dyn AddableToWire).collect();
    Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, max[2] - min[2]))
        .unwrap()
}

/// A cylinder starting at `at` and running `height` along `along`.
fn cylinder(at: [f64; 3], along: &Direction, radius: f64, height: f64) -> Shape {
    let axis = Point::new(at[0], at[1], at[2]).plane_axis_with(along);
    Shape::cylinder(&axis, radius, height).unwrap()
}

#[test]
fn round_and_rounded_tools_leave_the_gap_on_every_side() {
    let up = Direction::z();
    let rounded = {
        let cube = cuboid([-10.0; 3], [10.0; 3]);
        let mut fillet = cube.fillet().unwrap();
        for edge in cube.edges() {
            fillet.add(2.0, &edge).unwrap();
        }
        fillet.build().unwrap()
    };
    let rod = cylinder([0.0, 0.0, -10.0], &up, 5.0, 20.0);
    let tube = rod
        .subtract(&cylinder([0.0, 0.0, -11.0], &up, 3.0, 22.0))
        .unwrap();
    let cone = Shape::cone(
        &Point::new(0.0, 0.0, -10.0).plane_axis_with(&up),
        8.0,
        4.0,
        20.0,
    )
    .unwrap();
    for gap in [0.1, 0.2, 0.4, 1.0] {
        let tall = 2.0f64.mul_add(gap, 20.0);
        let grown_rod = PI * (5.0 + gap).powi(2) * tall;
        let grown_tube = grown_rod - PI * (3.0 - gap).powi(2) * tall;
        // The cone's side moves out square to itself, and its rims stay sharp.
        let slope: f64 = 0.2;
        let (low, high) = (
            8.0 + gap * (slope.mul_add(slope, 1.0).sqrt() + slope),
            4.0 + gap * (slope.mul_add(slope, 1.0).sqrt() - slope),
        );
        let grown_cone = PI * tall / 3.0 * (low * low + low * high + high * high);
        // The inner 16 mm cube of the rounded one, swept by a ball of its rounding plus the gap.
        let r = 2.0 + gap;
        let grown_rounded =
            4096.0 + 6.0 * 256.0 * r + 3.0 * PI * 16.0 * r * r + 4.0 / 3.0 * PI * r.powi(3);
        for (name, tool, expected) in [
            ("rod", &rod, grown_rod),
            ("tube", &tube, grown_tube),
            ("cone", &cone, grown_cone),
            ("rounded cube", &rounded, grown_rounded),
        ] {
            let (built, _, taken) = cut_out(tool, gap);
            assert!(built.errors.is_empty(), "{name} {gap}: {:?}", built.errors);
            assert!(
                (taken - expected).abs() < expected * 1e-5,
                "{name} {gap}: {taken} instead of {expected}"
            );
        }
    }
}

#[test]
fn a_slot_narrower_than_twice_the_gap_closes() {
    let slotted = cuboid([-10.0; 3], [10.0; 3])
        .subtract(&cuboid([-0.3, -11.0, 0.0], [0.3, 11.0, 11.0]))
        .unwrap();
    let (built, _, taken) = cut_out(&slotted, 0.2);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let open = 0.2 * 20.4 * 10.0;
    assert!((taken - (20.4f64.powi(3) - open)).abs() < 1e-6, "{taken}");
    let (built, _, taken) = cut_out(&slotted, 0.4);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((taken - 20.8f64.powi(3)).abs() < 1e-6, "{taken}");
}

fn target_of(built: &BuiltModel) -> &Shape {
    &built
        .bodies
        .iter()
        .find(|b| b.label.as_deref() == Some("Target"))
        .expect("the target stays")
        .shape
}

#[test]
fn a_closed_hollow_in_a_tool_counts_as_full() {
    let hollow = cuboid([-10.0; 3], [10.0; 3])
        .subtract(&cuboid([-5.0; 3], [5.0; 3]))
        .unwrap();
    for gap in [0.1, 0.4, 1.0] {
        let (built, _, taken) = cut_out(&hollow, gap);
        assert!(built.errors.is_empty(), "{gap}: {:?}", built.errors);
        let expected = 2.0f64.mul_add(gap, 20.0).powi(3);
        assert!((taken - expected).abs() < 1e-6, "{gap}: {taken}");
        assert_eq!(target_of(&built).solids().len(), 1);
    }
    // Without a gap a piece of the target stays loose in the hollow, next to the rest and the tool, as before.
    let (built, ..) = cut_out(&hollow, 0.0);
    assert_eq!(built.shape.solids().len(), 3);
}

/// How far from the middle of a 20 mm rod the flat lies that meets its round side at `degrees`.
fn flat_at(degrees: f64) -> f64 {
    5.0 * degrees.to_radians().cos()
}

/// A 20 mm rod with a flat that meets its round side at `degrees`.
fn flattened_rod(degrees: f64) -> Shape {
    cylinder([0.0, 0.0, -10.0], &Direction::z(), 5.0, 20.0)
        .subtract(&cuboid([flat_at(degrees), -6.0, -11.0], [6.0, 6.0, 11.0]))
        .unwrap()
}

/// The part of a circle of `radius` farther than `from` to one side and within `half` of the middle to both others.
fn segment(radius: f64, from: f64, half: f64) -> f64 {
    half.mul_add(
        (radius * radius - half * half).sqrt(),
        radius * radius * (half / radius).asin(),
    ) - 2.0 * half * from
}

#[test]
fn a_tool_whose_faces_meet_at_a_few_degrees_leaves_a_sound_cut() {
    for (degrees, gap) in [(2.0, 0.4), (5.0, 0.2), (5.0, 0.4)] {
        let (built, _, taken) = cut_out(&flattened_rod(degrees), gap);
        assert!(
            built.errors.is_empty(),
            "{degrees} {gap}: {:?}",
            built.errors
        );
        let (radius, flat) = (5.0 + gap, flat_at(degrees) + gap);
        let half = (radius * radius - flat * flat).sqrt();
        let area = PI.mul_add(radius * radius, -segment(radius, flat, half));
        let expected = area * 2.0f64.mul_add(gap, 20.0);
        let cut = target_of(&built);
        // The kernel adds up faces that miss their loose edges a little.
        assert!(
            (taken - expected).abs() < expected * 1e-3,
            "{degrees} {gap}: {taken} instead of {expected}"
        );
        assert!(cut.is_valid() && cut.is_closed_solid());
        let part = Product {
            name: "Cut".into(),
            content: Content::Part(cut.clone()),
        };
        let file = occara::step::write(&part).expect("the cut exports");
        let model = occara::step::read(&file).expect("the file reads");
        let [read] = &model.solids[..] else {
            panic!("one solid comes back");
        };
        let read = &read.shape;
        assert!(read.is_valid() && read.is_closed_solid());
        assert!((60.0f64.powi(3) - read.volume() - expected).abs() < expected * 1e-3);
    }
    // At 1 mm the kernel leaves the corner 0.09 mm loose, more than the 0.05 mm allowed.
    let (built, _, taken) = cut_out(&flattened_rod(5.0), 1.0);
    assert!(taken.abs() < 1e-6, "a failed cut leaves the target alone");
    assert!(matches!(
        combine_errors(&built)[..],
        [CombineError::GapTooLarge { .. }]
    ));
}

/// `tool` moved up to end 10 mm above the target of [`to_cut_out`], so its side leaves an edge in the target's top.
fn raised(tool: &Shape) -> Shape {
    tool.transform_op(&Transformation::translation(&Vector::new(0.0, 0.0, 30.0)))
        .shape()
        .unwrap()
}

/// The model of [`to_cut_out`] without a gap, with a fillet on the edge the cut leaves around `rim_at`.
fn with_filleted_rim(tool: &Shape, rim_at: [f64; 3]) -> (PersistentData, File) {
    let (mut pd, inputs, ..) = to_cut_out(tool, 0.0, Duration::ZERO);
    let built = pd.build_with(&inputs);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let off = |e: &Shape| {
        let at = NameRegistry::fingerprint(e).centroid;
        rim_at
            .iter()
            .zip(at)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
    };
    let rim = target_of(&built)
        .edges()
        .map(|e| Shape::from_edge(&e))
        .min_by(|a, b| off(a).total_cmp(&off(b)))
        .expect("the cut has a rim");
    assert!(off(&rim) < 1.0, "{}", off(&rim));
    let reference = built.names.reference(&rim, &built.shape).expect("named");
    add(
        &mut pd,
        COMBINE + 1,
        ModelingOperation::Fillet(Fillet {
            radius: 0.2,
            target: FilletTarget::Edges(vec![reference]),
        }),
    );
    (pd, inputs)
}

#[test]
fn a_fillet_that_fails_at_a_loose_corner_does_not_blame_its_radius() {
    let rim_at = [flat_at(5.0), 0.0, 30.0];
    let (mut pd, inputs) = with_filleted_rim(&raised(&flattened_rod(5.0)), rim_at);
    let built = pd.build_with(&inputs);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    change(&mut pd, CombineChange::SetGap(0.4));
    let built = pd.build_with(&inputs);
    let [error] = &built.errors[..] else {
        panic!("the fillet fails: {:?}", built.errors);
    };
    let WalkError::Fillet(FilletError::LooseCorner { edge }) = &error.error else {
        panic!("the corner is to blame: {}", error.error);
    };
    assert!(edge.0.is_some(), "the edge can be shown");
    assert_eq!(
        error.error.to_string(),
        format!("The fillet could not be built with a smaller radius either, and {edge} ends in a corner that is not exact, as the Gap of a Combine can leave one. Leave that edge out, or set that Gap to 0.")
    );
    // Without the time to try smaller radii the corner may not be the cause.
    let hurried = File {
        per_read: Duration::from_secs(3600),
        ..inputs
    };
    let built = pd.build_with(&hurried);
    assert!(!built
        .errors
        .iter()
        .any(|e| matches!(e.error, WalkError::Fillet(FilletError::LooseCorner { .. }))));
}

#[test]
fn a_tool_that_can_not_grow_fails_the_cut_with_its_cause() {
    let drilled = cuboid([-10.0; 3], [10.0; 3])
        .subtract(&cylinder([0.0, 0.0, -11.0], &Direction::z(), 0.3, 22.0))
        .unwrap();
    let crossed = cylinder([0.0, 0.0, -10.0], &Direction::z(), 5.0, 20.0)
        .fuse(&cylinder([-10.0, 0.0, 0.0], &Direction::x(), 3.0, 20.0))
        .unwrap();
    let failed = |tool: &Shape, gap: f64| {
        let (built, id, taken) = cut_out(tool, gap);
        assert!(taken.abs() < 1e-6, "a failed cut leaves the target alone");
        let [error] = combine_errors(&built).try_into().expect("one error");
        assert_eq!(error.ungrown(), Some(&id));
        (error, Box::new(id))
    };
    let (error, tool) = failed(&drilled, 0.4);
    assert_eq!(
        error,
        CombineError::GapTooLarge {
            tool,
            works: Length::mm(0.2),
        }
    );
    assert_eq!(
        error.to_string(),
        "This gap is too large for the tool. A gap of 0.2 mm works."
    );
    assert!(cut_out(&drilled, 0.2).0.errors.is_empty());
    let (error, tool) = failed(&crossed, 0.2);
    assert_eq!(error, CombineError::GapKernel { tool });
}

#[test]
fn a_tool_out_of_time_for_smaller_gaps_is_not_said_to_grow_by_none() {
    let drilled = cuboid([-10.0; 3], [10.0; 3])
        .subtract(&cylinder([0.0, 0.0, -11.0], &Direction::z(), 0.3, 22.0))
        .unwrap();
    let (built, id, taken) = cut_out_in(&drilled, 0.4, Duration::from_secs(3600));
    assert!(taken.abs() < 1e-6, "a failed cut leaves the target alone");
    let [error] = combine_errors(&built).try_into().expect("one error");
    assert_eq!(error.ungrown(), Some(&id));
    assert_eq!(error, CombineError::GapUntried { tool: Box::new(id) });
    assert_eq!(
        error.to_string(),
        "The app can't grow this tool by this gap. Try a smaller gap, or cut with a simpler body."
    );
}

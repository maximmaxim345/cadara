use modeling_module::body::Body;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{Plane, PlaneFrame, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData, Step};
use modeling_module::session_data::StepDraft;
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{ProfileError, WalkError};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const BOX_SKETCH: u128 = 1;
const PROFILE: u128 = 3;
const EXTRUDE: u128 = 4;
const NOTE_APART: &str = "Doesn't touch the body, so this becomes a separate part.";

/// A 2 x 2 x 2 box standing on the XY plane, volume 8.
fn cube() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        BOX_SKETCH,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            100,
            (0.0, 0.0),
            (2.0, 2.0),
        )),
    );
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(BOX_SKETCH),
            extent: ExtrudeExtent::Blind { depth: 2.0 },
            ..Extrude::default()
        }),
    );
    pd
}

/// A reference to the built face whose centroid lies at `at`.
fn face_at(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    let built = pd.build();
    let sub = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|s| {
            let c = NameRegistry::fingerprint(s).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the box has a face there");
    TopoRef {
        name: built
            .names
            .name_of(&sub)
            .expect("every face is named")
            .clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&sub),
        adjacency: vec![],
    }
}

fn blind(depth: f64, picked_mode: Option<ExtrudeMode>) -> Extrude {
    Extrude {
        extent: ExtrudeExtent::Blind { depth },
        picked_mode,
        ..Extrude::default()
    }
}

/// The volume of `pd` with `extrude` added as its last step.
fn volume_after(mut pd: PersistentData, extrude: Extrude) -> f64 {
    add(&mut pd, EXTRUDE, ModelingOperation::Extrude(extrude));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built.shape.volume()
}

#[test]
fn a_negative_depth_subtracts_until_a_mode_is_picked() {
    assert_eq!(blind(1.0, None).mode(), ExtrudeMode::Add);
    assert_eq!(blind(-1.0, None).mode(), ExtrudeMode::Subtract);
    let symmetric = Extrude {
        extent: ExtrudeExtent::Symmetric { depth: -1.0 },
        ..Extrude::default()
    };
    assert_eq!(symmetric.mode(), ExtrudeMode::Subtract);
    for picked in [ExtrudeMode::Add, ExtrudeMode::NewBody] {
        assert_eq!(blind(-1.0, Some(picked)).mode(), picked);
    }
    assert_eq!(
        blind(1.0, Some(ExtrudeMode::Subtract)).mode(),
        ExtrudeMode::Subtract
    );
}

#[test]
fn face_extrudes_follow_the_outward_normal_on_every_side() {
    let centers = [
        [1.0, 1.0, 0.0],
        [1.0, 1.0, 2.0],
        [1.0, 0.0, 1.0],
        [1.0, 2.0, 1.0],
        [0.0, 1.0, 1.0],
        [2.0, 1.0, 1.0],
    ];
    for center in centers {
        for (depth, volume) in [(0.5, 10.0), (-0.5, 6.0)] {
            let pd = cube();
            let extrude = Extrude {
                faces: vec![face_at(&pd, center)],
                regions: RegionSelection::Regions(vec![]),
                ..blind(depth, None)
            };
            let got = volume_after(pd, extrude);
            assert!((got - volume).abs() < 1e-6, "{center:?} {depth}: {got}");
        }
    }
}

#[test]
fn sketch_extrudes_go_along_the_plane_normal_without_flipping() {
    let top = |pd: &PersistentData| SketchPlane::Face {
        reference: Box::new(face_at(pd, [1.0, 1.0, 2.0])),
        frame_hint: PlaneFrame::new([0.0, 0.0, 2.0], [1.0, 0.0, 0.0]),
    };
    // XZ faces -Y, so a negative depth goes into the box behind it.
    let planes: [&dyn Fn(&PersistentData) -> SketchPlane; 2] =
        [&|_| SketchPlane::World(Plane::XZ), &top];
    for plane in planes {
        let mut pd = cube();
        let plane = plane(&pd);
        add(
            &mut pd,
            PROFILE,
            ModelingOperation::Sketch(rect_sketch(plane, 300, (0.5, 0.5), (1.5, 1.5))),
        );
        let profile = |depth, mode| Extrude {
            sketch_id: Uuid::from_u128(PROFILE),
            ..blind(depth, mode)
        };
        let pocket = volume_after(pd.clone(), profile(-0.5, None));
        assert!((pocket - 7.5).abs() < 1e-6, "{pocket}");
        let boss = volume_after(pd.clone(), profile(0.5, None));
        assert!((boss - 8.5).abs() < 1e-6, "{boss}");
        let mut away = pd;
        add(
            &mut away,
            EXTRUDE,
            ModelingOperation::Extrude(profile(0.5, Some(ExtrudeMode::Subtract))),
        );
        let built = away.build();
        assert!(
            (built.shape.volume() - 8.0).abs() < 1e-6,
            "a cut away from the box"
        );
        assert_eq!(built.warnings.len(), 1, "a cut removing nothing warns");
    }
}

#[test]
fn leaving_a_signed_extent_keeps_a_cut_the_sign_made() {
    for (depth, mode) in [(-1.0, ExtrudeMode::Subtract), (1.0, ExtrudeMode::Add)] {
        let mut extrude = blind(depth, None);
        extrude.set_extent(ExtrudeExtent::ThroughAll);
        assert_eq!(extrude.mode(), mode);
        extrude.set_extent(ExtrudeExtent::Blind { depth: 1.0 });
        assert_eq!(extrude.mode(), mode);
    }
}

#[test]
fn flip_reverses_the_depth_and_the_mode_follows_it() {
    for (depth, mode) in [(1.0, ExtrudeMode::Subtract), (-1.0, ExtrudeMode::Add)] {
        let mut extrude = blind(depth, None);
        extrude.flip();
        assert_eq!(extrude.extent, ExtrudeExtent::Blind { depth: -depth });
        assert_eq!(extrude.mode(), mode);
    }
}

#[test]
fn a_picked_mode_stays_through_a_flip() {
    let mut extrude = blind(2.0, Some(ExtrudeMode::Add));
    extrude.flip();
    assert_eq!(extrude.extent, ExtrudeExtent::Blind { depth: -2.0 });
    assert_eq!(extrude.mode(), ExtrudeMode::Add);
}

#[test]
fn picking_add_or_subtract_keeps_the_direction() {
    let mut extrude = blind(-2.0, None);
    extrude.pick_mode(ExtrudeMode::Add);
    assert_eq!(extrude.extent, ExtrudeExtent::Blind { depth: -2.0 });
    assert_eq!(extrude.mode(), ExtrudeMode::Add);
    let mut extrude = blind(2.0, None);
    extrude.pick_mode(ExtrudeMode::Subtract);
    assert_eq!(extrude.extent, ExtrudeExtent::Blind { depth: 2.0 });
    assert_eq!(extrude.mode(), ExtrudeMode::Subtract);
}

#[test]
fn a_negative_depth_adds_while_there_is_no_body() {
    let draft = |extrude: Extrude| Draft {
        item: Step {
            id: Uuid::from_u128(EXTRUDE),
            name: String::new(),
            operation: ModelingOperation::Extrude(extrude),
            part_number: None,
            expressions: vec![],
            suppressed: false,
            merged: false,
            joins_touching: true,
            piece_marks: vec![],
        },
        origin: DraftOrigin::New(None),
        preview: true,
        history: vec![],
        redo: vec![],
    };
    let sketch_only = {
        let mut steps = cube().steps().to_vec();
        steps.truncate(1);
        steps
    };
    for (steps, mode) in [
        (sketch_only, ExtrudeMode::Add),
        (cube().steps().to_vec(), ExtrudeMode::Subtract),
    ] {
        let mut extrude = blind(-1.0, None);
        extrude.settle_mode(draft(extrude.clone()).body_before(&steps));
        assert_eq!(extrude.mode(), mode);
    }
}

#[test]
fn a_parameter_crossing_zero_keeps_the_mode() {
    let mut pd = cube();
    pd.apply(ModelingTransaction::SetParameter(Parameter::new("h", "2")));
    pd.apply(ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(2),
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new("h", Units::default())),
        settled: None,
    });
    pd.apply(ModelingTransaction::SetParameter(Parameter::new("h", "-2")));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(
        (built.shape.volume() - 8.0).abs() < 1e-6,
        "the box grows downward"
    );
}

#[test]
fn an_add_that_stays_inside_the_body_warns() {
    for (depth, warning) in [
        (
            0.5,
            Some("This adds nothing. Press Flip to extrude the other way."),
        ),
        (-0.5, None),
    ] {
        let mut pd = cube();
        add(
            &mut pd,
            PROFILE,
            ModelingOperation::Sketch(rect_sketch(
                SketchPlane::World(Plane::XY),
                300,
                (0.5, 0.5),
                (1.5, 1.5),
            )),
        );
        add(
            &mut pd,
            EXTRUDE,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(PROFILE),
                ..blind(depth, Some(ExtrudeMode::Add))
            }),
        );
        let built = pd.build();
        let messages: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
        assert_eq!(messages, warning.into_iter().collect::<Vec<_>>(), "{depth}");
    }
}

#[test]
fn an_extrude_its_depth_sign_sets_names_the_mode_to_pick() {
    for (depth, warning) in [
        (0.5, "This adds nothing. Pick Subtract to cut it."),
        (
            -0.5,
            "This cut removes nothing. Press Flip, then pick Subtract, to cut the other way.",
        ),
    ] {
        let mut pd = cube();
        add(
            &mut pd,
            PROFILE,
            ModelingOperation::Sketch(rect_sketch(
                SketchPlane::World(Plane::XY),
                300,
                (0.5, 0.5),
                (1.5, 1.5),
            )),
        );
        add(
            &mut pd,
            EXTRUDE,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(PROFILE),
                ..blind(depth, None)
            }),
        );
        let built = pd.build();
        let messages: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
        assert_eq!(messages, [warning], "{depth}");
    }
}

#[test]
fn a_cut_away_from_the_body_warns() {
    for (depth, warning) in [
        (
            -0.5,
            Some("This cut removes nothing. Press Flip to cut the other way."),
        ),
        (0.5, None),
    ] {
        let mut pd = cube();
        add(
            &mut pd,
            PROFILE,
            ModelingOperation::Sketch(rect_sketch(
                SketchPlane::World(Plane::XY),
                300,
                (0.5, 0.5),
                (1.5, 1.5),
            )),
        );
        add(
            &mut pd,
            EXTRUDE,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(PROFILE),
                ..blind(depth, Some(ExtrudeMode::Subtract))
            }),
        );
        let built = pd.build();
        let messages: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
        assert_eq!(messages, warning.into_iter().collect::<Vec<_>>(), "{depth}");
    }
}

#[test]
fn a_cut_removing_the_whole_body_fails_and_keeps_it() {
    let mut pd = cube();
    let top = face_at(&pd, [1.0, 1.0, 2.0]);
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            faces: vec![top],
            regions: RegionSelection::Regions(vec![]),
            ..blind(-3.0, Some(ExtrudeMode::Subtract))
        }),
    );
    let built = pd.build();
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    assert_eq!(errors, [&WalkError::Profile(ProfileError::RemovesBody)]);
    assert!((built.shape.volume() - 8.0).abs() < 1e-6);
}

/// The [`cube`] with a 1 x 1 x 1 extrude in `mode` sketched from `min` along X, apart from the
/// cube from 3 on.
fn cube_and_extrude_at(min: f64, mode: ExtrudeMode) -> PersistentData {
    let mut pd = cube();
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            300,
            (min, 0.0),
            (min + 1.0, 1.0),
        )),
    );
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(PROFILE),
            ..blind(1.0, Some(mode))
        }),
    );
    pd
}

fn notes(built: &BuiltModel) -> Vec<&str> {
    built.notes.iter().map(|n| n.message.as_str()).collect()
}

#[test]
fn a_cut_beside_the_body_names_no_flip() {
    let built = cube_and_extrude_at(3.0, ExtrudeMode::Subtract).build();
    let messages: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(messages, ["This cut removes nothing."]);
}

#[test]
fn an_add_apart_from_the_body_builds_a_separate_part() {
    let built = cube_and_extrude_at(3.0, ExtrudeMode::Add).build();
    assert_eq!(built.bodies.len(), 2);
    assert!((built.shape.volume() - 9.0).abs() < 1e-6);
}

#[test]
fn an_add_apart_from_the_body_reports_no_warning() {
    assert!(cube_and_extrude_at(3.0, ExtrudeMode::Add)
        .build()
        .warnings
        .is_empty());
}

#[test]
fn an_add_apart_from_the_body_notes_that_it_becomes_a_separate_part() {
    let built = cube_and_extrude_at(3.0, ExtrudeMode::Add).build();
    assert_eq!(notes(&built), [NOTE_APART]);
}

#[test]
fn an_add_touching_the_body_has_no_note() {
    assert!(cube_and_extrude_at(2.0, ExtrudeMode::Add)
        .build()
        .notes
        .is_empty());
}

#[test]
fn a_new_body_apart_from_the_body_has_no_note() {
    assert!(cube_and_extrude_at(3.0, ExtrudeMode::NewBody)
        .build()
        .notes
        .is_empty());
}

const SIDE_BODY: u128 = 6;

/// The [`cube`] with a new body extruded from its +X face.
fn cube_and_side_body() -> PersistentData {
    let mut pd = cube();
    let side = face_at(&pd, [2.0, 1.0, 1.0]);
    add(
        &mut pd,
        SIDE_BODY,
        ModelingOperation::Extrude(Extrude {
            faces: vec![side],
            regions: RegionSelection::Regions(vec![]),
            ..blind(1.0, Some(ExtrudeMode::NewBody))
        }),
    );
    pd
}

#[test]
fn editing_a_step_keeps_its_part_while_previewed() {
    let pd = cube_and_side_body();
    let step = pd.steps()[2].clone();
    assert_eq!(step.id, Uuid::from_u128(SIDE_BODY));
    let session = SessionData {
        draft: Some(Draft {
            item: step,
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    };
    let ids = |bodies: &[Body]| bodies.iter().map(|b| b.id.clone()).collect::<Vec<_>>();
    assert_eq!(
        ids(&pd.build_session(&session).bodies),
        ids(&pd.build().bodies)
    );
}

#[test]
fn an_add_apart_from_touching_bodies_keeps_them_apart() {
    let mut pd = cube_and_side_body();
    let before = pd.build().bodies;
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            300,
            (5.0, 0.0),
            (6.0, 1.0),
        )),
    );
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(PROFILE),
            ..blind(1.0, Some(ExtrudeMode::Add))
        }),
    );
    let built = pd.build();
    assert_eq!(built.bodies.len(), 3);
    for (kept, body) in before.iter().zip(&built.bodies) {
        assert_eq!((&kept.id, kept.number), (&body.id, body.number));
    }
    assert_eq!(notes(&built), [NOTE_APART]);
}

#[test]
fn an_add_of_several_regions_takes_in_a_body_it_encloses() {
    let mut pd = cube();
    let raised = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: 1.0,
    };
    add(
        &mut pd,
        5,
        ModelingOperation::Sketch(rect_sketch(raised, 500, (5.0, 5.0), (6.0, 6.0))),
    );
    add(
        &mut pd,
        6,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(5),
            ..blind(1.0, Some(ExtrudeMode::NewBody))
        }),
    );
    let mut regions = rect_sketch(SketchPlane::World(Plane::XY), 300, (4.0, 4.0), (7.0, 7.0));
    let apart = rect_sketch(SketchPlane::World(Plane::XY), 400, (10.0, 0.0), (11.0, 1.0));
    regions.points.extend(apart.points);
    regions.entities.extend(apart.entities);
    add(&mut pd, PROFILE, ModelingOperation::Sketch(regions));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(PROFILE),
            ..blind(3.0, Some(ExtrudeMode::Add))
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let volume: f64 = built.shape.solids().iter().map(Shape::volume).sum();
    assert!(
        (volume - (8.0 + 27.0 + 3.0)).abs() < 1e-6,
        "the enclosed body leaves no solid of its own, got {volume}"
    );
}

#[test]
fn a_first_add_of_regions_apart_notes_its_parts_until_new_body_is_picked() {
    let mut sketch = rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), (1.0, 1.0));
    let apart = rect_sketch(SketchPlane::World(Plane::XY), 200, (3.0, 0.0), (4.0, 1.0));
    sketch.points.extend(apart.points);
    sketch.entities.extend(apart.entities);
    let mut pd = PersistentData::default();
    add(&mut pd, PROFILE, ModelingOperation::Sketch(sketch));
    let build = |picked| {
        let mut pd = pd.clone();
        add(
            &mut pd,
            EXTRUDE,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(PROFILE),
                ..blind(1.0, picked)
            }),
        );
        pd.build()
    };
    let (added, separate) = (build(None), build(Some(ExtrudeMode::NewBody)));
    assert_eq!((added.bodies.len(), separate.bodies.len()), (2, 2));
    assert!((added.shape.volume() - separate.shape.volume()).abs() < 1e-9);
    assert!(added.warnings.is_empty());
    assert_eq!(
        notes(&added),
        ["This makes 2 separate parts, since its pieces don't touch."]
    );
    assert!(separate.notes.is_empty());
}

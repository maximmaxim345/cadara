use modeling_module::operation::extrude::{Extrude, ExtrudeExtent};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData, Step};
use modeling_module::placement::Placement;
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{FilletError, PickedEdge, StepError, WalkError};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use std::f64::consts::PI;
use uuid::Uuid;
use web_time::Instant;

mod common;
use common::{add, rect_sketch, Stopped};

/// A 2 x 2 x 2 box standing on the XY plane.
fn cube() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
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
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 2.0 },
            ..Extrude::default()
        }),
    );
    pd
}

/// A reference to the face or edge of `pd` whose centroid lies at `at`.
fn reference_at(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    let built = pd.build();
    let sub = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
        .find(|s| {
            let c = NameRegistry::fingerprint(s).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the box has a subshape there");
    TopoRef {
        name: built.names.name_of(&sub).expect("named").clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&sub),
        adjacency: vec![],
    }
}

/// `pd` built while a new step running `operation` previews in its dialog.
fn previewed(pd: &PersistentData, operation: ModelingOperation) -> BuiltModel {
    pd.build_session(&drafting(operation))
}

fn drafting(operation: ModelingOperation) -> SessionData {
    SessionData {
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(9),
                name: String::new(),
                operation,
                part_number: None,
                expressions: vec![],
                suppressed: false,
                joins_touching: true,
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    }
}

fn volume(shapes: &[Shape]) -> f64 {
    shapes.iter().map(Shape::volume).sum()
}

#[test]
fn a_previewed_fillet_shows_the_material_it_rounds_off() {
    let pd = cube();
    let radius = 0.5;
    let edge = reference_at(&pd, [2.0, 2.0, 1.0]);
    let built = previewed(
        &pd,
        ModelingOperation::Fillet(Fillet {
            radius,
            target: FilletTarget::Edges(vec![edge]),
        }),
    );
    let preview = built.preview.expect("the session previews its draft");
    let rounded_off = (1.0 - PI / 4.0) * radius * radius * 2.0;
    let removed = volume(&preview.removed);
    assert!((removed - rounded_off).abs() < 1e-4, "{removed}");
    assert!(preview.added.is_empty());
    assert!((built.shape.volume() - (8.0 - rounded_off)).abs() < 1e-4);
}

#[test]
fn a_fillet_draft_outside_the_preview_still_reports_its_failure() {
    let pd = cube();
    let edge = reference_at(&pd, [2.0, 2.0, 1.0]);
    let mut session = drafting(ModelingOperation::Fillet(Fillet {
        radius: 5.0,
        target: FilletTarget::Edges(vec![edge]),
    }));
    session.draft.as_mut().expect("drafting").preview = false;
    let built = pd.build_session_with(&session, &Stopped(Instant::now()));
    let [StepError { step, error, .. }] = built.errors.as_slice() else {
        panic!("{:?}", built.errors);
    };
    assert_eq!(*step, Uuid::from_u128(9));
    assert!(
        matches!(
            error,
            WalkError::Fillet(FilletError::TooLarge {
                edge: PickedEdge(Some(0)),
                ..
            })
        ),
        "{error:?}"
    );
    assert!((built.shape.volume() - 8.0).abs() < 1e-6);
}

#[test]
fn a_fillet_failing_during_a_handle_drag_says_why_only_after_the_release() {
    let pd = cube();
    let edge = reference_at(&pd, [2.0, 2.0, 1.0]);
    let session = SessionData {
        handle_drag: true,
        ..drafting(ModelingOperation::Fillet(Fillet {
            radius: 5.0,
            target: FilletTarget::Edges(vec![edge]),
        }))
    };
    let errors: Vec<WalkError> = pd
        .build_session(&session)
        .errors
        .into_iter()
        .map(|e| e.error)
        .collect();
    assert_eq!(errors, [WalkError::Fillet(FilletError::KernelOnEdge)]);
}

#[test]
fn a_handle_drag_leaves_the_difference_out() {
    let pd = cube();
    let edge = reference_at(&pd, [2.0, 2.0, 1.0]);
    let session = SessionData {
        handle_drag: true,
        ..drafting(ModelingOperation::Fillet(Fillet {
            radius: 0.5,
            target: FilletTarget::Edges(vec![edge]),
        }))
    };
    let preview = pd
        .build_session(&session)
        .preview
        .expect("the session previews its draft");
    assert!(preview.removed.is_empty() && preview.added.is_empty());
    assert!(preview.handle.is_some(), "the handle stays while dragging");
}

#[test]
fn a_previewed_move_shows_where_the_body_goes_and_what_it_leaves() {
    let pd = cube();
    let body = pd.build().bodies[0].id.clone();
    let built = previewed(
        &pd,
        ModelingOperation::Move(MoveBody {
            body: Some(body),
            pivot: [1.0, 1.0, 1.0],
            placement: Placement {
                translation: [1.0, 0.0, 0.0],
                rotation_deg: [0.0; 3],
            },
        }),
    );
    let preview = built.preview.expect("the session previews its draft");
    // Half the box overlaps where it was, the other half moves out of it.
    let added = volume(&preview.added);
    let removed = volume(&preview.removed);
    assert!((added - 4.0).abs() < 1e-6, "{added}");
    assert!((removed - 4.0).abs() < 1e-6, "{removed}");
}

//! Fillets of several sets of edges, each with its own radius.

use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::fillet::{Fillet, FilletChange, FilletTarget, RadiusSet};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::{extrude::Extrude, extrude::ExtrudeExtent};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData, Step};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{FilletError, InputError, PickedEdge, WalkError};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::PI;
use uuid::Uuid;
use web_time::Instant;

mod common;
use common::{add, rect_sketch, Stopped};

const FILLET: u128 = 9;

/// Where the middles of some edges of [`cube`] lie.
const FRONT: [f64; 3] = [5.0, 0.0, 10.0];
const BACK: [f64; 3] = [5.0, 10.0, 10.0];
const LEFT: [f64; 3] = [0.0, 5.0, 10.0];
const UPRIGHT: [f64; 3] = [0.0, 0.0, 5.0];
const BELOW: [f64; 3] = [5.0, 0.0, 0.0];

/// A cube 10 wide standing on XY with its corner at the origin.
fn cube() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            100,
            (0.0, 0.0),
            (10.0, 10.0),
        )),
    );
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 10.0 },
            ..Extrude::default()
        }),
    );
    pd
}

/// The cube with the upright edge at (10, 10) rounded, so its top rim there is one chain of tangent edges.
fn rounded_cube() -> PersistentData {
    let mut pd = cube();
    let corner = edge_at(&pd, [10.0, 10.0, 5.0]);
    add(
        &mut pd,
        3,
        ModelingOperation::Fillet(Fillet::new(4.0, FilletTarget::Edges(vec![corner]))),
    );
    pd
}

/// The rim's two straight edges and the arc between them.
const RIM: [[f64; 3]; 2] = [[3.0, 10.0, 10.0], [10.0, 3.0, 10.0]];

fn edge_at(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|s| {
            let c = NameRegistry::fingerprint(s).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the model has an edge there");
    TopoRef {
        name: built.names.name_of(&edge).expect("named").clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&edge),
        adjacency: vec![],
    }
}

const fn set_id(place: usize) -> Uuid {
    Uuid::from_u128(1000 + place as u128)
}

/// A fillet with one set per entry of `sets`: its radius and the middles of its edges in `pd`.
fn fillet(pd: &PersistentData, sets: &[(f64, &[[f64; 3]])]) -> Fillet {
    let picked =
        |edges: &[[f64; 3]]| -> Vec<TopoRef> { edges.iter().map(|&at| edge_at(pd, at)).collect() };
    let mut fillet = Fillet::new(sets[0].0, FilletTarget::Edges(picked(sets[0].1)));
    fillet.more_sets = sets
        .iter()
        .enumerate()
        .skip(1)
        .map(|(place, (radius, edges))| RadiusSet {
            id: set_id(place),
            radius: *radius,
            edges: picked(edges),
        })
        .collect();
    fillet
}

fn with(pd: &PersistentData, fillet: Fillet) -> PersistentData {
    let mut pd = pd.clone();
    add(&mut pd, FILLET, ModelingOperation::Fillet(fillet));
    pd
}

fn error_of(pd: &PersistentData, fillet: Fillet) -> WalkError {
    let built = with(pd, fillet).build_with(&Stopped(Instant::now()));
    let [error] = built.errors.as_slice() else {
        panic!("{:?}", built.errors);
    };
    error.error.clone()
}

fn volume(built: &BuiltModel) -> f64 {
    assert_eq!(built.errors, []);
    built.shape.volume()
}

/// What rounding `length` of a square edge with `radius` takes off.
fn rounded_off(length: f64, radius: f64) -> f64 {
    length * radius * radius * (1.0 - PI / 4.0)
}

fn edit(change: FilletChange) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id: Uuid::from_u128(FILLET),
        change: ModelingChange::Fillet(change),
    }
}

fn messages(built: &BuiltModel) -> Vec<&str> {
    built.warnings.iter().map(|w| w.message.as_str()).collect()
}

#[test]
fn each_set_rounds_its_edges_with_its_own_radius() {
    let pd = cube();
    let fillet = fillet(&pd, &[(1.0, &[FRONT]), (3.0, &[BACK])]);
    let volume = volume(&with(&pd, fillet).build());
    let expected = 1000.0 - rounded_off(10.0, 1.0) - rounded_off(10.0, 3.0);
    assert!((volume - expected).abs() < 1e-6, "{volume} != {expected}");
}

#[test]
fn three_radii_meeting_at_a_corner_blend_into_a_closed_solid() {
    let pd = cube();
    let fillet = fillet(&pd, &[(1.0, &[FRONT]), (2.0, &[LEFT]), (4.0, &[UPRIGHT])]);
    let built = with(&pd, fillet).build();
    assert_eq!(built.errors, []);
    assert!(built.shape.is_valid() && built.shape.shells_are_closed());
    assert_eq!(built.shape.solids().len(), 1);
    let patches = built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
        .filter(|name| name.step == Uuid::from_u128(FILLET))
        .collect::<Vec<_>>();
    // One rounded face per edge and the patch in the corner, named after all three edges.
    assert_eq!(patches.len(), 4, "{patches:?}");
    assert!(patches.iter().any(|name| name.parents.len() == 3));
}

#[test]
fn a_fillet_with_one_radius_saves_as_it_did_before_sets() {
    let saved = serde_json::to_value(Fillet::default()).expect("the fillet serializes");
    assert_eq!(
        saved,
        serde_json::json!({ "radius": 0.1, "target": { "Edges": [] } })
    );
    let read: Fillet = serde_json::from_value(saved).expect("the fillet reads");
    assert_eq!(read, Fillet::default());
}

#[test]
fn a_set_without_edges_changes_nothing() {
    let pd = cube();
    let one = fillet(&pd, &[(1.0, &[FRONT])]);
    let waiting = fillet(&pd, &[(1.0, &[FRONT]), (3.0, &[])]);
    let built = with(&pd, waiting).build();
    assert_eq!(built.warnings, []);
    assert!((volume(&built) - volume(&with(&pd, one).build())).abs() < 1e-9);
}

#[test]
fn edges_of_a_chain_an_earlier_set_rounds_take_its_radius_and_are_counted() {
    let pd = rounded_cube();
    let one = fillet(&pd, &[(1.0, &[RIM[0]])]);
    let both = fillet(&pd, &[(1.0, &[RIM[0]]), (2.0, &[RIM[1], UPRIGHT])]);
    let upright = fillet(&pd, &[(1.0, &[RIM[0]]), (2.0, &[UPRIGHT])]);
    let built = with(&pd, both).build();
    assert_eq!(
        messages(&built),
        ["In set 2, 1 picked edge lies on a chain of edges set 1 rounds, so it takes the radius of set 1."]
    );
    assert!((volume(&built) - volume(&with(&pd, upright).build())).abs() < 1e-9);
    assert!(volume(&built) < volume(&with(&pd, one).build()));
}

#[test]
fn an_edge_picked_in_two_sets_takes_the_radius_of_the_first() {
    let pd = cube();
    let twice = fillet(&pd, &[(1.0, &[FRONT]), (3.0, &[FRONT, BACK])]);
    let once = fillet(&pd, &[(1.0, &[FRONT]), (3.0, &[BACK])]);
    let built = with(&pd, twice).build();
    assert_eq!(built.warnings.len(), 1);
    assert!((volume(&built) - volume(&with(&pd, once).build())).abs() < 1e-9);
}

#[test]
fn a_set_too_large_for_its_edge_is_named_with_a_radius_that_builds() {
    let pd = cube();
    let error = error_of(&pd, fillet(&pd, &[(1.0, &[FRONT]), (12.0, &[BELOW, BACK])]));
    let WalkError::FilletSet {
        set: 1,
        error: FilletError::TooLarge { edge, builds },
    } = error
    else {
        panic!("{error:?}");
    };
    let message = error.to_string();
    assert!(
        message.starts_with("In set 2, the fillet is larger than the face beside Edge "),
        "{message}"
    );
    assert!(edge.0.is_some());
    let advised = fillet(&pd, &[(1.0, &[FRONT]), (builds.to_mm(), &[BELOW, BACK])]);
    assert_eq!(with(&pd, advised).build().errors, []);
}

#[test]
fn sets_meeting_across_a_face_name_both_edges_and_a_radius_that_builds() {
    let pd = cube();
    let sets = |radius: f64| fillet(&pd, &[(4.0, &[FRONT]), (8.0, &[BACK])]).resized(radius);
    let error = error_of(&pd, sets(8.0));
    let WalkError::FilletSet {
        set: 1,
        error:
            FilletError::MeetsSet {
                edge: PickedEdge(Some(0)),
                other: PickedEdge(Some(0)),
                set: 0,
                builds,
            },
    } = error
    else {
        panic!("{error:?}");
    };
    assert!((5.0..=6.0).contains(&builds.to_mm()), "{builds}");
    assert_eq!(
        error.to_string(),
        format!("In set 2, the fillets on Edge 1 and Edge 1 of set 1 meet across the face between them. Try a radius of {builds} or less in this set, or a smaller one in set 1.")
    );
    assert_eq!(with(&pd, sets(builds.to_mm())).build().errors, []);
}

trait Resized {
    /// The fillet with `radius` in its second set.
    fn resized(self, radius: f64) -> Self;
}

impl Resized for Fillet {
    fn resized(mut self, radius: f64) -> Self {
        self.more_sets[0].radius = radius;
        self
    }
}

/// A reference like `edge` to an edge no step made.
fn lost(mut edge: TopoRef) -> TopoRef {
    edge.name.step = Uuid::from_u128(77);
    edge.fingerprint.centroid = [500.0; 3];
    edge
}

#[test]
fn a_lost_edge_is_counted_in_its_set() {
    let pd = cube();
    let mut fillet = fillet(&pd, &[(1.0, &[FRONT]), (2.0, &[BACK, UPRIGHT])]);
    let gone = &mut fillet.more_sets[0].edges[1];
    *gone = lost(gone.clone());
    let built = with(&pd, fillet).build();
    assert_eq!(built.errors, []);
    assert_eq!(
        messages(&built),
        ["In set 2, 1 of 2 picked edges was lost after an earlier step changed."]
    );
    assert_eq!(
        built.warnings[0].pick_again,
        Some(WalkError::FilletSet {
            set: 1,
            error: FilletError::MissingTarget
        })
    );
}

#[test]
fn a_set_that_lost_every_edge_fails_the_step_by_its_name() {
    let pd = cube();
    let mut fillet = fillet(&pd, &[(1.0, &[FRONT]), (2.0, &[BACK])]);
    let gone = &mut fillet.more_sets[0].edges[0];
    *gone = lost(gone.clone());
    assert_eq!(
        error_of(&pd, fillet).to_string(),
        "In set 2, the picked edges are no longer in the model. Pick the edges again."
    );
}

#[test]
fn the_error_of_a_set_names_the_edge_in_that_set() {
    let pd = cube();
    let fillet = fillet(&pd, &[(1.0, &[FRONT]), (12.0, &[BACK])]);
    let back = fillet.more_sets[0].edges[0].name.clone();
    let error = error_of(&pd, fillet.clone());
    let pd = with(&pd, fillet);
    let step = pd.steps().last().expect("the fillet was added");
    assert_eq!(step.named_edge(&error), Some(&back));
}

#[test]
fn editing_a_fillet_into_another_replays_as_that_fillet() {
    let pd = cube();
    let from = fillet(
        &pd,
        &[(1.0, &[FRONT]), (2.0, &[BACK]), (3.0, &[UPRIGHT, BELOW])],
    );
    let mut to = from.clone();
    to.more_sets.remove(0);
    to.more_sets[0].radius = 4.0;
    to.more_sets[0].edges.pop();
    to.more_sets.push(RadiusSet {
        id: Uuid::from_u128(5),
        radius: 0.5,
        edges: vec![],
    });
    let mut edited = from.clone();
    for change in from.changes_to(&to) {
        edited.apply_change(change);
    }
    assert_eq!(edited, to);
}

#[test]
fn edits_of_one_set_leave_an_earlier_edit_of_another_in_the_draft() {
    let radius = |set: usize, radius: f64| {
        edit(FilletChange::SetRadiusOf {
            set: set_id(set),
            radius,
        })
    };
    assert!(radius(1, 2.0).supersedes(&radius(1, 1.0)));
    assert!(!radius(2, 2.0).supersedes(&radius(1, 1.0)));
    assert!(!radius(1, 2.0).supersedes(&edit(FilletChange::SetRadius(1.0))));
}

#[test]
fn removing_one_set_after_another_removes_both() {
    let remove = |set: usize| edit(FilletChange::RemoveSet(set_id(set)));
    assert!(!remove(2).supersedes(&remove(1)));
}

fn typed(pd: &mut PersistentData, set: usize, text: &str) {
    pd.apply(ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(FILLET),
        input: Input::Number(Number::RadiusOf(set_id(set))),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    });
}

#[test]
fn the_radius_of_a_set_reads_parameters() {
    let pd = cube();
    let sets = |second| fillet(&pd, &[(1.0, &[FRONT]), (second, &[BACK])]);
    let mut driven = with(&pd, sets(1.0));
    driven.apply(ModelingTransaction::SetParameter(Parameter::new(
        "r", "2 mm",
    )));
    typed(&mut driven, 1, "r + 1 mm");
    let three = volume(&with(&pd, sets(3.0)).build());
    assert!((volume(&driven.build()) - three).abs() < 1e-9);
}

#[test]
fn a_radius_that_does_not_evaluate_is_named_by_its_set() {
    let pd = cube();
    let mut pd = with(&pd, fillet(&pd, &[(1.0, &[FRONT]), (2.0, &[BACK])]));
    typed(&mut pd, 1, "missing");
    let errors = pd.build().errors;
    let [error] = errors.as_slice() else {
        panic!("{errors:?}");
    };
    assert!(
        matches!(
            error.error,
            WalkError::Input(InputError::Expression {
                label: "Set 2 radius",
                ..
            })
        ),
        "{error:?}"
    );
}

#[test]
fn removing_a_set_drops_what_its_radius_was_typed_as() {
    let pd = cube();
    let mut pd = with(&pd, fillet(&pd, &[(1.0, &[FRONT]), (2.0, &[BACK])]));
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "r", "2 mm",
    )));
    typed(&mut pd, 1, "r");
    pd.apply(edit(FilletChange::RemoveSet(set_id(1))));
    let step = pd.steps().last().expect("the fillet was added");
    assert_eq!(step.expressions, []);
}

#[test]
fn a_fillet_of_several_radii_has_no_chamfer() {
    let pd = cube();
    assert!(fillet(&pd, &[(1.0, &[FRONT])]).to_chamfer().is_some());
    let several = fillet(&pd, &[(1.0, &[FRONT]), (2.0, &[BACK])]);
    assert_eq!(several.to_chamfer(), None);
}

#[test]
fn a_previewed_fillet_has_a_handle_for_the_radius_of_every_set() {
    let pd = cube();
    let operation = ModelingOperation::Fillet(fillet(
        &pd,
        &[(1.0, &[FRONT]), (2.0, &[BACK]), (3.0, &[UPRIGHT])],
    ));
    let built = pd.build_session(&SessionData {
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(FILLET),
                name: String::new(),
                operation,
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
    assert!(preview.handle.is_some());
    let numbers: Vec<Number> = preview.number_handles.iter().map(|(n, _)| *n).collect();
    assert_eq!(
        numbers,
        [Number::RadiusOf(set_id(1)), Number::RadiusOf(set_id(2))]
    );
}

//! Fillets of several sets of edges, each with its own radius.

use modeling_module::expression::Parameter;
use modeling_module::number::Number;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent};
use modeling_module::operation::fillet::{Fillet, FilletChange, RadiusSet};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::step_error::{FilletError, InputError, PickedEdge, WalkError};
use modeling_module::topo::name::{TopoName, TopoRef};
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::add;
use common::fillets::*;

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

/// Adds `corners` drawn on XZ, `offset` from it, extruded by `depth` around their plane.
fn slab(pd: &mut PersistentData, id: u128, offset: f64, corners: &[(f64, f64)], depth: f64) {
    let point = |i: usize| Uuid::from_u128(id * 100 + (i % corners.len()) as u128);
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XZ).with_offset(offset),
        points: corners
            .iter()
            .enumerate()
            .map(|(i, &(x, y))| {
                let pos = Point2D::new(x, y);
                (point(i), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..corners.len())
            .map(|i| {
                let (start, end) = (point(i), point(i + 1));
                let line = Uuid::from_u128(id * 100 + 50 + i as u128);
                (line, SketchEntity::Line { start, end })
            })
            .collect(),
        ..Sketch::default()
    };
    add(pd, id, ModelingOperation::Sketch(sketch));
    let extrude = Extrude {
        sketch_id: Uuid::from_u128(id),
        extent: ExtrudeExtent::Symmetric { depth },
        ..Extrude::default()
    };
    add(pd, id + 1, ModelingOperation::Extrude(extrude));
}

/// The kernel refuses these radii with the large one first, though their fillets lie apart.
#[test]
fn sets_that_build_as_steps_of_their_own_build_together_in_any_order() {
    let mut pd = PersistentData::default();
    let angle = [
        (0.0, 0.0),
        (80.0, 0.0),
        (80.0, 8.0),
        (8.0, 8.0),
        (8.0, 60.0),
        (0.0, 60.0),
    ];
    slab(&mut pd, 1, 0.0, &angle, 50.0);
    slab(
        &mut pd,
        3,
        15.0,
        &[(8.0, 50.0), (60.0, 8.0), (8.0, 8.0)],
        5.0,
    );
    let tops = [[4.0, -25.0, 60.0], [4.0, 25.0, 60.0]];
    let around_rib = [
        [8.0, -21.25, 8.0],
        [34.0, -17.5, 29.0],
        [8.0, -17.5, 29.0],
        [34.0, -17.5, 8.0],
    ];
    let mut steps = with(&pd, fillet(&pd, &[(8.0, &tops)]));
    let second = fillet(&pd, &[(2.0, &around_rib)]);
    add(&mut steps, FILLET + 1, ModelingOperation::Fillet(second));
    let expected = volume(&steps.build());
    for sets in [
        [(8.0, tops.as_slice()), (2.0, around_rib.as_slice())],
        [(2.0, around_rib.as_slice()), (8.0, tops.as_slice())],
    ] {
        let built = with(&pd, fillet(&pd, &sets)).build();
        assert!((volume(&built) - expected).abs() < 1e-6);
        let of_first = |name: &TopoName| {
            let edge = edge_at(&pd, sets[0].1[0]).name;
            name.step == Uuid::from_u128(FILLET) && name.parents == [edge]
        };
        let rounded = built
            .shape
            .faces()
            .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
            .filter(of_first)
            .count();
        assert_eq!(rounded, 1);
    }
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
        end: None,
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

#[test]
fn the_radius_of_a_set_reads_parameters() {
    let pd = cube();
    let sets = |second| fillet(&pd, &[(1.0, &[FRONT]), (second, &[BACK])]);
    let mut driven = with(&pd, sets(1.0));
    driven.apply(ModelingTransaction::SetParameter(Parameter::new(
        "r", "2 mm",
    )));
    typed(&mut driven, Number::RadiusOf(set_id(1)), "r + 1 mm");
    let three = volume(&with(&pd, sets(3.0)).build());
    assert!((volume(&driven.build()) - three).abs() < 1e-9);
}

#[test]
fn a_radius_that_does_not_evaluate_is_named_by_its_set() {
    let pd = cube();
    let mut pd = with(&pd, fillet(&pd, &[(1.0, &[FRONT]), (2.0, &[BACK])]));
    typed(&mut pd, Number::RadiusOf(set_id(1)), "missing");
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
    typed(&mut pd, Number::RadiusOf(set_id(1)), "r");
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
    let preview = previewed(&pd, operation);
    assert!(preview.handle.is_some());
    let numbers: Vec<Number> = preview.number_handles.iter().map(|(n, _)| *n).collect();
    assert_eq!(
        numbers,
        [Number::RadiusOf(set_id(1)), Number::RadiusOf(set_id(2))]
    );
}

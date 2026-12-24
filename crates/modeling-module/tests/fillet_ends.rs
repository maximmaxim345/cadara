//! Fillets whose radius changes along an edge.

use modeling_module::expression::Parameter;
use modeling_module::inputs::ProjectInputs;
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::fillet::{EndRadius, Fillet, FilletChange, FilletTarget};
use modeling_module::operation::{
    extrude::ExtrudeChange, ModelingChange, ModelingOperation, Operation,
};
use modeling_module::persistent_data::{BuiltModel, HandleAnchor, ModelingTransaction};
use modeling_module::step_error::{FilletError, WalkError};
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::{FRAC_1_SQRT_2, PI};
use uuid::Uuid;
use web_time::{Duration, Instant};

mod common;
use common::{add, fillets::*, saved_part};

/// The corners of [`cube`] at the ends of its front edge.
const FRONT_LEFT: [f64; 3] = [0.0, 0.0, 10.0];
const FRONT_RIGHT: [f64; 3] = [10.0, 0.0, 10.0];

/// The radius with which the rounded edge leaves the side of the cube facing against `axis`, from the area it takes there.
fn radius_on_side(built: &BuiltModel, axis: usize, at: f64) -> f64 {
    assert_eq!(built.errors, []);
    let side = built
        .shape
        .faces()
        .find(|f| {
            let c = f.centroid().expect("faces have a centroid");
            ([c.x(), c.y(), c.z()][axis] - at).abs() < 1e-6
        })
        .expect("the cube has that side");
    ((100.0 - side.area().expect("the side has an area")) / (1.0 - PI / 4.0)).sqrt()
}

#[test]
fn a_changing_radius_holds_its_values_at_the_ends_of_the_edge() {
    let pd = cube();
    let built = with(&pd, changing(&pd, &[FRONT], FRONT_LEFT, [1.0, 3.0])).build();
    assert!((radius_on_side(&built, 0, 0.0) - 1.0).abs() < 1e-3);
    assert!((radius_on_side(&built, 0, 10.0) - 3.0).abs() < 1e-3);
}

#[test]
fn starting_at_the_other_end_swaps_the_radii() {
    let pd = cube();
    let built = with(&pd, changing(&pd, &[FRONT], FRONT_RIGHT, [1.0, 3.0])).build();
    assert!((radius_on_side(&built, 0, 0.0) - 3.0).abs() < 1e-3);
    assert!((radius_on_side(&built, 0, 10.0) - 1.0).abs() < 1e-3);
}

#[test]
fn the_same_radius_at_both_ends_builds_the_fillet_of_one_radius() {
    let pd = cube();
    let same = changing(&pd, &[FRONT], FRONT_LEFT, [2.0, 2.0]);
    let one = fillet(&pd, &[(2.0, &[FRONT])]);
    assert_eq!(
        volume(&with(&pd, same).build()).to_bits(),
        volume(&with(&pd, one).build()).to_bits()
    );
}

#[test]
fn a_radius_changes_over_a_whole_chain_whichever_of_its_edges_are_picked() {
    let pd = rounded_cube();
    let start = [0.0, 10.0, 10.0];
    let volumes: Vec<f64> = [&RIM[..1], &RIM[1..], &RIM[..]]
        .map(|edges| {
            let built = with(&pd, changing(&pd, edges, start, [1.0, 3.0])).build();
            assert!((radius_on_side(&built, 0, 0.0) - 1.0).abs() < 1e-3);
            assert!((radius_on_side(&built, 1, 0.0) - 3.0).abs() < 1e-3);
            built.shape.volume()
        })
        .to_vec();
    assert!(
        volumes.iter().all(|v| (v - volumes[0]).abs() < 1e-3),
        "{volumes:?}"
    );
}

#[test]
fn a_radius_does_not_change_over_edges_that_form_no_chain() {
    let pd = cube();
    let mut fillet = changing(&pd, &[FRONT], FRONT_LEFT, [1.0, 2.0]);
    fillet.target = FilletTarget::Edges(picked(&pd, &[FRONT, BACK]));
    assert_eq!(error_of(&pd, fillet), FilletError::SeveralChains.into());
}

#[test]
fn a_chain_all_the_way_around_has_no_ends_to_change_between() {
    let sharp = cube();
    let mut pd = sharp.clone();
    let uprights = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)].map(|(x, y)| [x, y, 5.0]);
    let rounding = Fillet::new(2.0, FilletTarget::Edges(picked(&sharp, &uprights)));
    add(&mut pd, 3, ModelingOperation::Fillet(rounding));
    let rim = picked(&pd, &[FRONT]);
    let fillet = Fillet {
        end: changing(&sharp, &[FRONT], FRONT_LEFT, [0.5, 1.0]).end,
        ..Fillet::new(0.5, FilletTarget::Edges(rim.clone()))
    };
    assert_eq!(error_of(&pd, fillet), FilletError::ClosedChain.into());
    assert_eq!(pd.build().radius_ends(&rim), Err(FilletError::ClosedChain));
}

#[test]
fn a_start_that_is_no_end_of_the_edge_fails_the_set_holding_it() {
    let pd = cube();
    let mut two = fillet(&pd, &[(1.0, &[BACK]), (1.0, &[FRONT])]);
    two.more_sets[0].end = Some(Box::new(EndRadius {
        radius: 2.0,
        start: end_at(&pd, &[BACK], [0.0, 10.0, 10.0]),
    }));
    let error = error_of(&pd, two);
    assert_eq!(
        error,
        WalkError::FilletSet {
            set: 1,
            error: FilletError::UnclearStart
        }
    );
    assert_eq!(
        error.to_string(),
        "In set 2, it is no longer clear which end of the edge has the start radius. Pick the edge again."
    );
}

#[test]
fn a_fillet_references_the_steps_its_start_is_found_by() {
    let pd = cube();
    for part in 0..3 {
        let mut two = fillet(&pd, &[(1.0, &[BACK]), (1.0, &[FRONT])]);
        let mut start = end_at(&pd, &[FRONT], FRONT_LEFT);
        start.references_mut()[part].name.step = Uuid::from_u128(77);
        two.more_sets[0].end = Some(Box::new(EndRadius { radius: 2.0, start }));
        let steps = ModelingOperation::Fillet(two).referenced_steps();
        assert!(steps.contains(&Uuid::from_u128(77)), "{part}");
    }
}

#[test]
fn the_start_stays_at_its_corner_when_the_body_grows() {
    let pd = cube();
    let mut pd = with(&pd, changing(&pd, &[FRONT], FRONT_LEFT, [1.0, 3.0]));
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(2),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
            depth: 12.0,
        })),
    });
    let built = pd.build();
    assert_eq!(built.errors, []);
    let left = built
        .shape
        .faces()
        .find(|f| f.centroid().is_some_and(|c| c.x().abs() < 1e-6))
        .expect("the block has a left side");
    let gone = 120.0 - left.area().expect("the side has an area");
    assert!((gone - (1.0 - PI / 4.0)).abs() < 1e-3, "{gone}");
}

#[test]
fn a_changing_radius_too_large_for_the_edge_advises_one_that_builds() {
    let pd = cube();
    // A little past the face the rounding still builds and runs out over the far edge.
    let error = error_of(&pd, changing(&pd, &[FRONT], FRONT_LEFT, [1.0, 20.0]));
    let WalkError::Fillet(FilletError::TooLarge { builds, .. } | FilletError::Smaller { builds }) =
        error
    else {
        panic!("{error:?}");
    };
    assert!(builds.to_mm() >= 10.0, "{builds}");
    let advised = changing(&pd, &[FRONT], FRONT_LEFT, [1.0, builds.to_mm()]);
    assert_eq!(with(&pd, advised).build().errors, []);
}

#[test]
fn a_changing_radius_and_a_constant_one_build_together() {
    let pd = cube();
    let mut both = changing(&pd, &[FRONT], FRONT_LEFT, [1.0, 3.0]);
    let alone = volume(&with(&pd, both.clone()).build());
    both.more_sets = fillet(&pd, &[(1.0, &[FRONT]), (2.0, &[BACK])]).more_sets;
    let built = with(&pd, both).build();
    assert!((volume(&built) - (alone - rounded_off(10.0, 2.0))).abs() < 1e-6);
}

#[test]
fn both_radii_read_parameters() {
    let pd = cube();
    let mut driven = with(&pd, changing(&pd, &[FRONT], FRONT_LEFT, [2.0, 2.0]));
    driven.apply(ModelingTransaction::SetParameter(Parameter::new(
        "r", "1 mm",
    )));
    typed(&mut driven, Number::Radius, "r");
    typed(&mut driven, Number::EndRadius, "r * 3");
    let built = driven.build();
    assert!((radius_on_side(&built, 0, 0.0) - 1.0).abs() < 1e-3);
    assert!((radius_on_side(&built, 0, 10.0) - 3.0).abs() < 1e-3);
}

#[test]
fn going_back_to_one_radius_drops_what_the_end_radius_was_typed_as() {
    let pd = cube();
    let mut pd = with(&pd, changing(&pd, &[FRONT], FRONT_LEFT, [1.0, 3.0]));
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "r", "1 mm",
    )));
    typed(&mut pd, Number::Radius, "r");
    typed(&mut pd, Number::EndRadius, "r * 3");
    pd.apply(edit(FilletChange::SetEnd {
        set: None,
        end: None,
    }));
    let step = pd.steps().last().expect("the fillet was added");
    let inputs: Vec<_> = step.expressions.iter().map(|(input, _)| *input).collect();
    assert_eq!(inputs, [Input::Number(Number::Radius)]);
}

#[test]
fn editing_the_ends_of_every_set_replays_as_the_edited_fillet() {
    let pd = cube();
    let from = {
        let mut fillet = fillet(&pd, &[(1.0, &[FRONT]), (2.0, &[BACK]), (3.0, &[UPRIGHT])]);
        fillet.end = changing(&pd, &[FRONT], FRONT_LEFT, [1.0, 3.0]).end;
        fillet.more_sets[0].end = changing(&pd, &[BACK], [0.0, 10.0, 10.0], [2.0, 4.0]).end;
        fillet
    };
    let mut to = from.clone();
    to.end = changing(&pd, &[FRONT], FRONT_RIGHT, [1.0, 2.0]).end;
    to.more_sets[0].end = None;
    to.more_sets[1].end = changing(&pd, &[UPRIGHT], [0.0, 0.0, 0.0], [3.0, 1.0]).end;
    for (from, to) in [(&from, &to), (&to, &from)] {
        let mut edited = from.clone();
        for change in from.changes_to(to) {
            edited.apply_change(change);
        }
        assert_eq!(&edited, to);
    }
}

#[test]
fn an_edit_of_one_end_radius_replaces_only_earlier_edits_of_it() {
    let radius = |set: Option<usize>, radius: f64| {
        edit(FilletChange::SetEndRadius {
            set: set.map(set_id),
            radius,
        })
    };
    assert!(radius(None, 2.0).supersedes(&radius(None, 1.0)));
    assert!(!radius(Some(1), 2.0).supersedes(&radius(None, 1.0)));
    assert!(!radius(None, 2.0).supersedes(&edit(FilletChange::SetRadius(1.0))));
}

#[test]
fn a_fillet_that_changes_along_its_edge_has_no_chamfer() {
    let pd = cube();
    let changing = changing(&pd, &[FRONT], FRONT_LEFT, [1.0, 3.0]);
    assert_eq!(changing.to_chamfer(), None);
}

#[test]
fn a_changing_radius_has_a_handle_at_each_end_that_moves_with_its_radius() {
    let pd = cube();
    let fillet = changing(&pd, &[FRONT], FRONT_LEFT, [1.0, 3.0]);
    let preview = previewed(&pd, ModelingOperation::Fillet(fillet));
    let [(Number::EndRadius, end)] = preview.number_handles.as_slice() else {
        panic!("{:?}", preview.number_handles);
    };
    let start = preview
        .handle
        .clone()
        .expect("the start radius has a handle");
    for (anchor, corner) in [(start, FRONT_LEFT), (end.clone(), FRONT_RIGHT)] {
        let HandleAnchor::Arrow { origin, direction } = anchor else {
            panic!("{anchor:?}");
        };
        assert!(
            (0..3).all(|i| (origin[i] - corner[i]).abs() < 1e-6),
            "{origin:?}"
        );
        // From the corner to the middle of a rounding of radius 1.
        let along = 1.0 - FRAC_1_SQRT_2;
        let expected = [0.0, along, -along];
        assert!(
            (0..3).all(|i| (direction[i] - expected[i]).abs() < 2e-2),
            "{direction:?}"
        );
    }
}

/// A clock that jumps a minute ahead every time it is read, so no trial builds explain a failure.
struct Hurried(std::sync::Mutex<Instant>);

impl ProjectInputs for Hurried {
    fn now(&self) -> Instant {
        let mut now = self
            .0
            .lock()
            .expect("no test panics while it reads the clock");
        *now += Duration::from_secs(60);
        *now
    }
}

#[test]
fn a_changing_radius_that_makes_the_body_cross_itself_fails() {
    // The kernel returns a shape that fails its own checks here, though every face of it draws.
    let pd = saved_part(include_bytes!("data/coil.log"));
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .find(|e| {
            e.sample(3).is_some_and(|points| {
                let p = &points[1];
                (p.x() + 5.0).abs() < 0.1 && p.y().abs() < 0.1 && (p.z() - 9.25).abs() < 0.1
            })
        })
        .expect("the coil meets its shaft there");
    let edge = built
        .names
        .reference(&Shape::from_edge(&edge), &built.shape)
        .expect("the edge is named");
    for start in built
        .radius_ends(std::slice::from_ref(&edge))
        .expect("the edge has two ends")
    {
        let fillet = Fillet {
            end: Some(Box::new(EndRadius { radius: 1.0, start })),
            ..Fillet::new(0.5, FilletTarget::Edges(vec![edge.clone()]))
        };
        let clock = Hurried(std::sync::Mutex::new(Instant::now()));
        let built = with(&pd, fillet).build_with(&clock);
        assert_eq!(built.errors.len(), 1, "valid: {}", built.shape.is_valid());
    }
}

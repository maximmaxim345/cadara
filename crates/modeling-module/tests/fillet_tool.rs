//! The Fillet dialog driven through its tool, without a UI.

mod common;
use common::dialog::Dialog;
use common::fillets::{cube, picked, BACK, FRONT};
use modeling_module::number::Number;
use modeling_module::operation::fillet::Fillet;
use modeling_module::operation::ModelingOperation;
use modeling_module::tool::fillet::{self, FilletInput};
use modeling_module::tool::last_sizes::{LastSizes, StartSizes};
use modeling_module::tool::sizes::Rounding;
use uuid::Uuid;

const SECOND: Uuid = Uuid::from_u128(77);

fn change(dialog: &mut Dialog, change: impl FnOnce(&mut Fillet)) {
    dialog.edit(|operation| match operation {
        ModelingOperation::Fillet(fillet) => change(fillet),
        other => panic!("expected a fillet, got {other:?}"),
    });
}

#[test]
fn every_set_asks_for_its_edges_and_an_edge_moves_to_the_set_that_takes_it() {
    let part = cube();
    let [first, second] = [[FRONT], [BACK]].map(|at| picked(&part, &at));
    let mut dialog = Dialog::open(&part, ModelingOperation::Fillet(Fillet::default()));
    assert_eq!(
        dialog.refusal().as_deref(),
        Some("Pick the edges to round, or faces for all their edges.")
    );
    change(&mut dialog, |f| {
        assert!(!fillet::takes_set(f), "one set at a time waits for edges");
        fillet::take_edges(f, FilletInput::Edges, [&first[..], &second].concat());
        assert!(fillet::takes_set(f));
        let resolved = f.clone();
        fillet::add_set(f, SECOND, &resolved);
        assert_eq!(f.set(SECOND).unwrap().radius, f.radius);
    });
    assert_eq!(
        dialog.refusal().as_deref(),
        Some("Pick the edges of set 2, or remove the set.")
    );
    let model = part.build();
    change(&mut dialog, |f| {
        let before = f.clone();
        let input = FilletInput::SetEdges(SECOND);
        fillet::take_edges(f, input, second.clone());
        fillet::take_from_others(f, &before, input, Some(&model));
        assert_eq!(f.edges_of_set(0), Some(&first[..]));
        assert_eq!(f.edges_of_set(1), Some(&second[..]));
    });
    dialog.accept();
}

#[test]
fn removing_the_first_set_puts_the_second_in_its_place_with_its_numbers() {
    let part = cube();
    let [first, second] = [[FRONT], [BACK]].map(|at| picked(&part, &at));
    let mut two = Fillet::default();
    fillet::take_edges(&mut two, FilletInput::Edges, first.clone());
    let resolved = two.clone();
    fillet::add_set(&mut two, SECOND, &resolved);
    fillet::take_edges(&mut two, FilletInput::SetEdges(SECOND), second.clone());
    two.more_sets[0].radius = 0.25;

    let mut kept = two.clone();
    assert_eq!(fillet::remove_set(&mut kept, 1), vec![]);
    assert_eq!(kept.edges_of_set(0), Some(&first[..]));

    let moved = fillet::remove_set(&mut two, 0);
    assert_eq!(moved, vec![(Number::Radius, Number::RadiusOf(SECOND))]);
    assert_eq!((two.radius, two.edges_of_set(0)), (0.25, Some(&second[..])));
    assert!(two.more_sets.is_empty());
    assert_eq!(
        fillet::remove_set(&mut two, 0),
        vec![],
        "the only set stays"
    );
}

#[test]
fn a_new_fillet_starts_with_the_last_radius_else_one_that_suits_the_part() {
    let started = |last: Option<f64>, side| {
        let mut sizes = LastSizes::default();
        if let Some(radius) = last {
            let accepted = Fillet {
                radius,
                ..Fillet::default()
            };
            let accepted = ModelingOperation::Fillet(accepted);
            sizes.remember(&accepted, Rounding::Millimeters);
        }
        let mut new = Fillet::default();
        let from = StartSizes {
            last: sizes.of(Rounding::Millimeters),
            side,
            rounding: Rounding::Millimeters,
        };
        fillet::start(&mut new, &from);
        new.radius
    };
    assert_eq!(started(Some(3.0), Some(40.0)), 3.0);
    assert_eq!(started(None, Some(40.0)), 2.0);
    assert_eq!(started(None, None), 1.0);
}

#[test]
fn a_changing_radius_follows_its_edges_and_starts_at_the_other_end() {
    let part = cube();
    let model = part.build();
    let [front, back] = [[FRONT], [BACK]].map(|at| picked(&part, &at));
    let mut held = Fillet::default();
    fillet::take_edges(&mut held, FilletInput::Edges, front.clone());
    let ends = model.radius_ends(&front).expect("one edge has two ends");
    held.end = fillet::changing_end(&held, 0, ends[0].clone());
    let end = held.end.clone().expect("it changes now");
    assert_eq!((end.radius, &end.start), (held.radius, &ends[0]));
    assert_eq!(
        fillet::changing_end(&held, 0, ends[0].clone()),
        None,
        "it changes already"
    );

    let swapped = fillet::swapped_end(&held, 0, ends.clone(), &model).expect("it changes");
    assert_eq!(swapped.start, ends[1]);
    held.end = Some(swapped);
    let back_again = fillet::swapped_end(&held, 0, ends.clone(), &model);
    assert_eq!(back_again.expect("it changes").start, ends[0]);

    let before = held.clone();
    fillet::follow_ends(&mut held, &before, &model);
    assert_eq!(held, before, "the edges are the same");
    fillet::take_edges(&mut held, FilletInput::Edges, back.clone());
    fillet::follow_ends(&mut held, &before, &model);
    let start = held.end.expect("it still changes").start;
    assert_eq!(model.radius_end_at(&back, &start), Some(0));
    assert_eq!(model.radius_end_at(&front, &start), None);
}

#[test]
fn a_new_radius_fits_beside_its_edges() {
    let part = cube();
    let model = part.build();
    let mut new = Fillet::default();
    let millimeters = Rounding::Millimeters;
    fillet::take_edges(&mut new, FilletInput::Edges, picked(&part, &[FRONT]));
    fillet::size_to_edges(&mut new, &model, Some(3.0), millimeters);
    assert_eq!(new.radius, 3.0, "the last radius fits");
    fillet::size_to_edges(&mut new, &model, Some(300.0), millimeters);
    assert!(new.radius < 10.0, "{} on a cube of 10 mm", new.radius);
}

use super::common::dialog::Dialog;
use super::common::fillets::{cube, picked, FRONT};
use super::started;
use modeling_module::operation::chamfer::{Chamfer, SecondSize};
use modeling_module::operation::ModelingOperation;
use modeling_module::tool::chamfer::{self, SizeKind};

fn change(dialog: &mut Dialog, change: impl FnOnce(&mut Chamfer)) {
    dialog.edit(|operation| match operation {
        ModelingOperation::Chamfer(chamfer) => change(chamfer),
        other => panic!("expected a chamfer, got {other:?}"),
    });
}

#[test]
fn it_asks_for_edges_and_a_second_size_keeps_the_faces_its_distance_lies_on() {
    let part = cube();
    let edges = picked(&part, &[FRONT]);
    let mut dialog = Dialog::open(&part, ModelingOperation::Chamfer(Chamfer::default()));
    assert_eq!(
        dialog.refusal().as_deref(),
        Some("Pick the edges to chamfer, or faces for all their edges.")
    );
    let model = part.build();
    change(&mut dialog, |c| {
        chamfer::take_edges(c, edges.clone());
        assert_eq!(SizeKind::of(c), SizeKind::Equal);
        assert!(!chamfer::misses_sides(c), "one size needs no side");
        chamfer::set_size_kind(c, SizeKind::Two, c.distance, None, &[]);
        assert!(chamfer::misses_sides(c));
        chamfer::follow_sides(c, &[], &model);
        assert!(!chamfer::misses_sides(c));
        chamfer::flip(c);
    });
    change(&mut dialog, |c| {
        let before = c.uneven.clone().expect("it has two sizes");
        assert_eq!(before.size, SecondSize::Distance(c.distance));
        chamfer::set_size_kind(c, SizeKind::Equal, c.distance, Some(&before), &[]);
        assert_eq!(c.uneven, None);
        chamfer::set_size_kind(c, SizeKind::Angle, c.distance, Some(&before), &[]);
        assert_eq!(SizeKind::of(c), SizeKind::Angle);
        assert!(c.uneven.as_ref().is_some_and(|uneven| uneven.flip));
        assert_eq!(c.sides(), before.sides, "the faces come back");
    });
    dialog.accept();
}

#[test]
fn a_new_one_starts_with_the_last_distance_else_one_that_suits_the_part() {
    let new = |accepted, side| {
        started(accepted, side, |from| {
            let mut new = Chamfer::default();
            chamfer::start(&mut new, from);
            new.distance
        })
    };
    let accepted = Chamfer {
        distance: 3.0,
        ..Chamfer::default()
    };
    assert_eq!(
        new(Some(ModelingOperation::Chamfer(accepted)), Some(40.0)),
        3.0
    );
    assert_eq!(new(None, Some(20.0)), 2.0);
    assert_eq!(new(None, None), 1.0);
}

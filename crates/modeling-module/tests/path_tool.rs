//! The 3D path dialog's edits of its points: what they do to the path and to typed expressions.

use modeling_module::expression::{AngleUnit, Expression, LengthUnit, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::path::{Path3d, Path3dChange, PathBase, PointValue};
use modeling_module::operation::point::PointRef;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::session_data::{SessionChange, SessionData};
use modeling_module::tool::path::{new_path, path_through, HeldPoint};
use modeling_module::tool::StepTool;
use module::DataSection;
use uuid::Uuid;

const PATH: Uuid = Uuid::from_u128(100);
const A: Uuid = Uuid::from_u128(1);
const B: Uuid = Uuid::from_u128(2);
const C: Uuid = Uuid::from_u128(3);
const D: Uuid = Uuid::from_u128(4);
const MM: Units = Units {
    length: LengthUnit::Millimeter,
    angle: AngleUnit::Degree,
};
const INCHES: Units = Units {
    length: LengthUnit::Inch,
    angle: AngleUnit::Degree,
};

/// An open 3D path dialog in a part with the parameter `h` of 60 mm.
struct Dialog {
    part: PersistentData,
    session: SessionData,
}

impl Dialog {
    fn new() -> Self {
        let mut part = PersistentData::default();
        part.apply(ModelingTransaction::SetParameter(Parameter::new("h", "60")));
        let mut session = SessionData::default();
        session.apply(SessionChange::OpenDraft(StepTool::new_draft(
            PATH,
            "3D path 1".into(),
            ModelingOperation::Path(new_path([A, B])),
            None,
            None,
        )));
        Self { part, session }
    }

    fn act(&mut self, edits: impl FnOnce(&StepTool) -> Vec<ModelingTransaction>) -> usize {
        let edits = edits(&StepTool::new(&self.part, &self.session));
        let count = edits.len();
        for edit in edits {
            self.session.apply(SessionChange::EditDraft(edit));
        }
        count
    }

    fn add(&mut self, after: Uuid, new: Uuid) {
        self.act(|tool| tool.add_path_point(after, new, &nowhere, &[]));
    }

    fn type_in(&mut self, point: Uuid, value: PointValue, text: &str, units: Units) {
        self.act(|_| {
            vec![ModelingTransaction::SetExpression {
                step_id: PATH,
                input: input(point, value),
                expression: Some(Expression::new(text, units)),
                settled: None,
            }]
        });
    }

    /// The path with the values its expressions have now.
    fn path(&self) -> Path3d {
        match StepTool::new(&self.part, &self.session).resolved(&[]) {
            Some(ModelingOperation::Path(path)) => path,
            other => panic!("expected a path, got {other:?}"),
        }
    }

    fn text(&self, point: Uuid, value: PointValue) -> Option<String> {
        let draft = self.session.draft.as_ref().unwrap();
        (draft.item.expressions.iter())
            .find(|(held, _)| *held == input(point, value))
            .map(|(_, expression)| expression.text.clone())
    }

    #[track_caller]
    fn assert_at(&self, expected: &[[f64; 3]]) {
        let at = self.path().positions(&nowhere);
        let close = |a: &[f64; 3], b: &[f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9);
        assert!(
            at.len() == expected.len() && at.iter().zip(expected).all(|(a, b)| close(a, b)),
            "{at:?} is not {expected:?}"
        );
    }
}

/// A path without picked points.
const fn nowhere(_: &PointRef) -> Option<[f64; 3]> {
    None
}

const fn input(point: Uuid, value: PointValue) -> Input {
    Input::Number(Number::PathPoint { point, value })
}

/// Up by `h`, then two thirds of it along Y.
fn bent() -> Dialog {
    let mut dialog = Dialog::new();
    dialog.type_in(B, PointValue::Z, "h", MM);
    dialog.add(B, C);
    dialog.type_in(C, PointValue::Y, "h/1.5", MM);
    dialog.type_in(C, PointValue::Z, "0", MM);
    dialog.assert_at(&[[0.0; 3], [0.0, 0.0, 60.0], [0.0, 40.0, 60.0]]);
    dialog
}

#[test]
fn a_new_point_after_the_last_of_a_closed_path_goes_halfway_to_the_first() {
    let mut dialog = bent();
    dialog.act(|_| {
        vec![ModelingTransaction::Edit {
            step_id: PATH,
            change: ModelingChange::Path(Path3dChange::SetClosed(true)),
        }]
    });
    dialog.add(C, D);
    dialog.assert_at(&[
        [0.0; 3],
        [0.0, 0.0, 60.0],
        [0.0, 40.0, 60.0],
        [0.0, 20.0, 30.0],
    ]);
}

#[test]
fn a_new_point_goes_on_from_the_last_leg_by_20_mm() {
    let mut dialog = bent();
    dialog.add(C, D);
    dialog.assert_at(&[
        [0.0; 3],
        [0.0, 0.0, 60.0],
        [0.0, 40.0, 60.0],
        [0.0, 60.0, 60.0],
    ]);
    assert_eq!(
        dialog.text(B, PointValue::Z).as_deref(),
        Some("h"),
        "the points before keep what was typed"
    );
}

#[test]
fn a_new_point_between_two_halves_the_leg_and_its_expression() {
    let mut dialog = bent();
    dialog.add(A, D);
    dialog.assert_at(&[
        [0.0; 3],
        [0.0, 0.0, 30.0],
        [0.0, 0.0, 60.0],
        [0.0, 40.0, 60.0],
    ]);
    for half in [D, B] {
        assert_eq!(dialog.text(half, PointValue::Z).as_deref(), Some("h/2"));
    }
}

#[test]
fn a_new_point_before_one_from_the_origin_leaves_that_one_alone() {
    let mut dialog = bent();
    dialog.act(|tool| tool.measure_path_point(C, PathBase::Origin, &nowhere, &[]));
    dialog.add(B, D);
    let path = dialog.path();
    assert_eq!(path.point(C).unwrap().offset, [0.0, 40.0, 60.0]);
    assert_eq!(path.point(D).unwrap().offset, [0.0, 20.0, 0.0]);
}

#[test]
fn removing_a_point_keeps_the_others_in_place_and_adds_the_expressions() {
    let mut dialog = bent();
    dialog.act(|tool| tool.remove_path_point(B, &[]));
    dialog.assert_at(&[[0.0; 3], [0.0, 40.0, 60.0]]);
    assert_eq!(dialog.text(C, PointValue::Z).as_deref(), Some("h"));
    assert_eq!(dialog.text(B, PointValue::Z), None);

    let count = dialog.act(|tool| tool.remove_path_point(A, &[]));
    assert_eq!(count, 0, "a path keeps two points");
}

#[test]
fn removing_a_point_adds_a_plain_distance_and_an_expression() {
    let mut dialog = bent();
    dialog.add(C, D);
    dialog.type_in(D, PointValue::Y, "h", MM);
    dialog.type_in(D, PointValue::Z, "-10", MM);
    dialog.type_in(C, PointValue::Z, "h/2", MM);
    let last = dialog.path().positions(&nowhere)[3];
    dialog.act(|tool| tool.remove_path_point(C, &[]));
    dialog.assert_at(&[[0.0; 3], [0.0, 0.0, 60.0], last]);
    assert_eq!(dialog.text(D, PointValue::Y).as_deref(), Some("h/1.5 + h"));
    assert_eq!(
        dialog.text(D, PointValue::Z).as_deref(),
        Some("h/2 - 10 mm")
    );
}

#[test]
fn removing_a_point_from_the_origin_measures_the_next_one_from_there() {
    let mut dialog = bent();
    dialog.add(C, D);
    dialog.act(|tool| tool.measure_path_point(C, PathBase::Origin, &nowhere, &[]));
    let last = dialog.path().positions(&nowhere)[3];
    dialog.act(|tool| tool.remove_path_point(C, &[]));
    dialog.assert_at(&[[0.0; 3], [0.0, 0.0, 60.0], last]);
    assert_eq!(dialog.path().point(D).unwrap().from, PathBase::Origin);
}

#[test]
fn a_length_typed_in_inches_adds_to_one_in_millimeters() {
    let mut dialog = bent();
    dialog.add(C, D);
    dialog.type_in(C, PointValue::X, "2", INCHES);
    dialog.type_in(D, PointValue::X, "3", MM);
    dialog.type_in(C, PointValue::Y, "1", INCHES);
    let before = dialog.path().positions(&nowhere)[3];
    assert!((before[0] - 53.8).abs() < 1e-9 && (before[1] - 45.4).abs() < 1e-9);
    dialog.act(|tool| tool.remove_path_point(C, &[]));
    dialog.assert_at(&[[0.0; 3], [0.0, 0.0, 60.0], before]);
}

#[test]
fn the_first_point_may_go_with_the_second_taking_its_place() {
    let mut dialog = bent();
    dialog.type_in(A, PointValue::X, "5", MM);
    dialog.act(|tool| tool.remove_path_point(A, &[]));
    dialog.assert_at(&[[5.0, 0.0, 60.0], [5.0, 40.0, 60.0]]);
}

#[test]
fn measuring_from_the_origin_leaves_the_point_and_keeps_what_stays_true() {
    let mut dialog = bent();
    let at = dialog.path().positions(&nowhere);
    dialog.act(|tool| tool.measure_path_point(C, PathBase::Origin, &nowhere, &[]));
    dialog.assert_at(&at);
    assert_eq!(dialog.text(C, PointValue::Y).as_deref(), Some("h/1.5"));
    assert_eq!(
        dialog.text(C, PointValue::Z),
        None,
        "the height is a new number"
    );
    assert_eq!(dialog.path().point(C).unwrap().from, PathBase::Origin);

    dialog.act(|tool| tool.measure_path_point(C, PathBase::Previous, &nowhere, &[]));
    dialog.assert_at(&at);
    let again = dialog.act(|tool| tool.measure_path_point(C, PathBase::Previous, &nowhere, &[]));
    assert_eq!(again, 0);
}

#[test]
fn an_own_bend_radius_starts_at_the_path_s_and_goes_with_its_expression() {
    let mut dialog = bent();
    dialog.act(|tool| tool.own_path_radius(B, true, &[]));
    assert_eq!(dialog.path().point(B).unwrap().radius, Some(5.0));
    dialog.type_in(B, PointValue::Radius, "h/10", MM);
    assert_eq!(dialog.path().point(B).unwrap().radius, Some(6.0));
    dialog.act(|tool| tool.own_path_radius(B, false, &[]));
    assert_eq!(dialog.path().point(B).unwrap().radius, None);
    assert_eq!(dialog.text(B, PointValue::Radius), None);
}

/// A datum point at 10, 20, 30 to measure from.
const PICKED: PointRef = PointRef::Datum(Uuid::from_u128(50));

fn picked(point: &PointRef) -> Option<[f64; 3]> {
    (*point == PICKED).then_some([10.0, 20.0, 30.0])
}

impl Dialog {
    fn measure(&mut self, point: Uuid, base: PathBase) -> usize {
        self.act(|tool| tool.measure_path_point(point, base, &picked, &[]))
    }

    fn hold(&self, point: Uuid) -> HeldPoint {
        let tool = StepTool::new(&self.part, &self.session);
        tool.hold_path_point(point, &[]).unwrap()
    }

    fn drag(&mut self, held: &HeldPoint, offset: [f64; 3], onto: Option<PointRef>) -> usize {
        self.act(|tool| tool.drag_path_point(held, offset, onto, &[]))
    }

    #[track_caller]
    fn assert_at_picked(&self, expected: &[[f64; 3]]) {
        assert_eq!(self.path().positions(&picked), expected);
    }
}

#[test]
fn a_picked_point_takes_the_path_point_onto_it() {
    let mut dialog = bent();
    dialog.measure(B, PathBase::Point(PICKED));
    let on = [10.0, 20.0, 30.0];
    dialog.assert_at_picked(&[[0.0; 3], on, [10.0, 60.0, 30.0]]);
    assert_eq!(dialog.text(B, PointValue::Z), None, "no height is left");
    assert_eq!(dialog.text(C, PointValue::Y).as_deref(), Some("h/1.5"));
    assert_eq!(dialog.measure(B, PathBase::Point(PICKED)), 0);

    dialog.type_in(B, PointValue::X, "h", MM);
    dialog.measure(B, PathBase::Point(PICKED));
    dialog.assert_at_picked(&[[0.0; 3], on, [10.0, 60.0, 30.0]]);
    assert_eq!(
        dialog.text(B, PointValue::X),
        None,
        "picking it again puts it back"
    );

    dialog.type_in(B, PointValue::X, "5", MM);
    dialog.measure(B, PathBase::Previous);
    dialog.assert_at_picked(&[[0.0; 3], [15.0, 20.0, 30.0], [15.0, 60.0, 30.0]]);
}

#[test]
fn a_new_point_after_a_picked_one_goes_on_from_there() {
    let mut dialog = bent();
    dialog.measure(C, PathBase::Point(PICKED));
    dialog.act(|tool| tool.add_path_point(B, D, &picked, &[]));
    dialog.assert_at_picked(&[
        [0.0; 3],
        [0.0, 0.0, 60.0],
        [5.0, 10.0, 45.0],
        [10.0, 20.0, 30.0],
    ]);
}

#[test]
fn a_drag_keeps_the_expressions_of_the_distances_it_leaves_alone() {
    let mut dialog = bent();
    dialog.type_in(C, PointValue::X, "h/6", MM);
    let held = dialog.hold(C);
    assert_eq!(
        dialog.drag(&held, [10.0, 40.0, 0.0], None),
        0,
        "nothing moved"
    );

    dialog.drag(&held, [10.0, 55.0, 0.0], None);
    dialog.assert_at(&[[0.0; 3], [0.0, 0.0, 60.0], [10.0, 55.0, 60.0]]);
    assert_eq!(dialog.text(C, PointValue::X).as_deref(), Some("h/6"));
    assert_eq!(dialog.text(C, PointValue::Y), None);
    assert_eq!(dialog.text(B, PointValue::Z).as_deref(), Some("h"));

    dialog.drag(&held, [10.0, 40.0, 0.0], None);
    assert_eq!(
        dialog.text(C, PointValue::Y).as_deref(),
        Some("h/1.5"),
        "a drag back to its start changes nothing"
    );
}

#[test]
fn a_drag_over_a_point_measures_from_it_until_it_goes_on() {
    let mut dialog = bent();
    let held = dialog.hold(B);
    dialog.drag(&held, [9.0, 21.0, 60.0], Some(PICKED));
    assert_eq!(dialog.path().point(B).unwrap().from.picked(), Some(&PICKED));
    dialog.assert_at_picked(&[[0.0; 3], [10.0, 20.0, 30.0], [10.0, 60.0, 30.0]]);
    assert_eq!(dialog.text(B, PointValue::Z), None);

    dialog.drag(&held, [9.0, 0.0, 60.0], None);
    dialog.assert_at(&[[0.0; 3], [9.0, 0.0, 60.0], [9.0, 40.0, 60.0]]);
    assert_eq!(dialog.path().point(B).unwrap().from, PathBase::Previous);
    assert_eq!(dialog.text(B, PointValue::Z).as_deref(), Some("h"));
}

#[test]
fn points_picked_first_make_a_path_through_them() {
    let one = path_through(vec![(A, PICKED)], B);
    let on = [10.0, 20.0, 30.0];
    assert_eq!(one.positions(&picked), [on, [10.0, 20.0, 50.0]]);

    let other = PointRef::Datum(Uuid::from_u128(51));
    let two = path_through(vec![(A, PICKED), (C, other.clone())], B);
    let bases: Vec<_> = two.points.iter().map(|p| (p.id, p.from.picked())).collect();
    assert_eq!(bases, [(A, Some(&PICKED)), (C, Some(&other))]);
}

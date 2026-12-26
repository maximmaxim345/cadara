//! What becomes of edits written apart from a rename, a deletion or an Undo of what they edit,
//! on a real part, with either writer holding the higher key
//! (`docs/specs/history-semantics.md` section 16).

#[path = "common/peers.rs"]
mod peers;

use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
    ORIGIN,
};
use modeling_module::operation::sketch_edit::trim_changes;
use modeling_module::operation::sketch_fillet::{fillet_changes, CornerSize};
use modeling_module::operation::sketch_pattern::{
    copy_id, AngleSpread, PatternKind, SketchPattern,
};
use modeling_module::operation::sketch_polygon::{polygon_part, PolygonPart};
use modeling_module::operation::sketch_spline::SplinePoint;
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{
    Delete, ModelingTransaction, PersistentData, Rename, Reorder,
};
use modeling_module::ModelingModule;
use peers::{
    assert_alike, both_orders, bracket, bracket_of, commit_all, corner_of, create, depth, hexagon,
    line, new_part, plain_rectangle, point, polygon, resolved_depth, sketch_both_ways, sketch_edit,
    sync, take_control, Draws, Peer, CORNER, EXTRUDE, FILLET, POLYGON, SKETCH,
};
use project::{
    ChangeBuilder, ChooseError, DataId, DocumentId, LogKey, ModuleRegistry, Path, ProjectView,
    ViewReport,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use uuid::Uuid;

fn arrange(
    peer: &mut Peer,
    reg: &ModuleRegistry,
    plan: impl FnOnce(&ProjectView, &mut ChangeBuilder),
) -> LogKey {
    let view = peer.project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    plan(&view, &mut cb);
    peer.project.apply_changes(cb, reg).unwrap();
    peer.last()
}

fn path(text: &str) -> Path {
    Path::new(text.into()).unwrap()
}

fn set(name: &str, text: &str) -> ModelingTransaction {
    ModelingTransaction::SetParameter(Parameter::new(name, text))
}

fn rename(from: &str, to: &str) -> ModelingTransaction {
    ModelingTransaction::RenameParameter {
        from: from.into(),
        to: to.into(),
    }
}

fn delete_parameter(name: &str, value: Option<&str>) -> ModelingTransaction {
    ModelingTransaction::DeleteParameter {
        name: name.into(),
        value: value.map(Into::into),
        settled: None,
    }
}

fn typed_depth(text: &str) -> ModelingTransaction {
    ModelingTransaction::SetExpression {
        step_id: EXTRUDE,
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    }
}

fn delete_step(id: Uuid) -> ModelingTransaction {
    ModelingTransaction::Delete(Delete {
        id,
        name: String::new(),
    })
}

/// The parameters with their expressions, without those that only raise a clock.
fn parameters(data: &PersistentData) -> Vec<(String, String)> {
    data.parameters()
        .iter()
        .filter(|p| !p.name.starts_with("pad_"))
        .map(|p| (p.name.clone(), p.expression.text.clone()))
        .collect()
}

fn named(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter()
        .map(|(name, text)| ((*name).to_string(), (*text).to_string()))
        .collect()
}

/// The expression the depth of the extrude was typed as.
fn depth_text(data: &PersistentData) -> Option<String> {
    let step = data.steps().iter().find(|s| s.id == EXTRUDE).unwrap();
    step.expressions.first().map(|(_, e)| e.text.clone())
}

fn typed_radius(text: &str) -> ModelingTransaction {
    ModelingTransaction::SetExpression {
        step_id: FILLET,
        input: Input::Number(Number::Radius),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    }
}

/// The expression the radius of the fillet was typed as.
fn radius_text(data: &PersistentData) -> Option<String> {
    let step = data.steps().iter().find(|s| s.id == FILLET).unwrap();
    step.expressions.first().map(|(_, e)| e.text.clone())
}

fn steps(peer: &Peer, reg: &ModuleRegistry) -> Vec<Uuid> {
    peer.data(reg).steps().iter().map(|s| s.id).collect()
}

/// The lost edits as their entry and object.
fn lost(peer: &Peer, reg: &ModuleRegistry) -> Vec<(LogKey, Value)> {
    peer.lost(reg)
        .into_iter()
        .map(|lost| (lost.entry, lost.object))
        .collect()
}

#[test]
fn a_value_set_apart_from_a_rename_goes_to_the_new_name() {
    let reg = modules::registry();
    both_orders(&bracket(&reg), &reg, |mut alex, mut robin| {
        alex.commit(&reg, rename("w", "width"));
        robin.commit(&reg, set("w", "12"));
        robin.commit(&reg, typed_depth("w * 2"));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let data = alex.data(&reg);
        assert_eq!(parameters(&data), named(&[("width", "12")]));
        assert_eq!(depth_text(&data).as_deref(), Some("width * 2"));
        assert!(alex.lost(&reg).is_empty());
        assert!(alex.items(&reg).is_empty());
    });
}

/// `create_view` starts from what earlier views replayed, which the repairs registered since then
/// change.
#[test]
fn repairs_registered_later_apply_to_what_earlier_views_replayed() {
    let reg = modules::registry();
    let mut without = ModuleRegistry::new();
    without.register_field_writes::<ModelingModule>();
    let base = bracket(&reg);
    let (mut alex, mut robin) = (base.fork(1), base.fork(2));
    alex.commit(&reg, rename("w", "width"));
    robin.get_ahead_of(&alex, &reg);
    robin.commit(&reg, set("w", "12"));
    sync(&mut [&mut alex, &mut robin], &reg);
    let opened = alex.snapshot();
    assert_ne!(opened.data(&without), alex.data(&reg), "no repairs");
    assert_eq!(opened.data(&reg), alex.data(&reg));
}

#[test]
fn a_value_set_apart_from_a_delete_does_not_bring_the_parameter_back() {
    let reg = modules::registry();
    both_orders(&bracket(&reg), &reg, |mut alex, mut robin| {
        alex.commit(&reg, delete_parameter("w", Some("10")));
        let set_w = robin.commit(&reg, set("w", "12"));
        let again = robin.commit(&reg, set("w", "14"));
        robin.commit(&reg, typed_depth("w * 2"));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let data = alex.data(&reg);
        assert_eq!(parameters(&data), []);
        assert_eq!(depth_text(&data), None, "a plain number is only its value");
        assert_eq!(peers::depth_of(&alex, &reg), 20.0);
        let w = json!({ "parameter": "w" });
        assert_eq!(lost(&alex, &reg), [(set_w, w.clone()), (again, w)]);
    });
}

#[test]
fn a_dimension_typed_apart_from_a_delete_leaves_the_sketch_where_the_delete_settled_it() {
    let reg = modules::registry();
    let (width, height) = (Uuid::from_u128(130), Uuid::from_u128(131));
    let typed = |dimension: Uuid, text: &str| ModelingTransaction::SetExpression {
        step_id: SKETCH,
        input: Input::Dimension(dimension),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    };
    let ModelingOperation::Sketch(mut sketch) = plain_rectangle() else {
        unreachable!("a rectangle is a sketch");
    };
    sketch.points[0].1.fixed = true;
    for (id, a, b, value) in [(width, 0, 1, 40.0), (height, 1, 2, 25.0)] {
        let constraint = SketchConstraint::Distance {
            a: point(a),
            b: point(b),
            value,
            axis: DistanceAxis::Aligned,
        };
        sketch.constraints.push((id, constraint));
    }
    let mut base = bracket_of(&reg, ModelingOperation::Sketch(sketch));
    base.commit(&reg, typed(width, "w * 4"));
    let mut shown = Vec::new();
    both_orders(&base, &reg, |mut alex, mut robin| {
        alex.commit(&reg, set("w", "12"));
        alex.commit(&reg, delete_parameter("w", Some("12")));
        let settled = alex.sketch(&reg);
        robin.commit(&reg, typed(height, "w * 3"));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let sketch = alex.sketch(&reg);
        assert_eq!(sketch.points, settled.points);
        let corner = sketch.point_position(point(1)).unwrap();
        assert!((corner.distance(Point2D::new(0.0, 0.0)) - 48.0).abs() < 1e-6);
        let typed = sketch.constraints.iter().find(|(id, _)| *id == height);
        assert!(matches!(
            typed,
            Some((_, SketchConstraint::Distance { value: 36.0, .. }))
        ));
        shown.push(sketch);
    });
    assert_eq!(shown[0], shown[1]);
}

#[test]
fn a_parameter_deleted_and_made_again_keeps_the_value_of_who_did() {
    let reg = modules::registry();
    both_orders(&bracket(&reg), &reg, |mut alex, mut robin| {
        alex.commit(&reg, delete_parameter("w", None));
        alex.commit(&reg, set("w", "20"));
        let set_w = robin.commit(&reg, set("w", "12"));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert_eq!(parameters(&alex.data(&reg)), named(&[("w", "20")]));
        assert_eq!(lost(&alex, &reg), [(set_w, json!({ "parameter": "w" }))]);
        assert!(alex.items(&reg).is_empty());
    });
}

#[test]
fn a_parameter_deleted_apart_from_its_rename_is_gone_under_both_names() {
    let reg = modules::registry();
    both_orders(&bracket(&reg), &reg, |mut alex, mut robin| {
        alex.commit(&reg, delete_parameter("w", None));
        robin.commit(&reg, rename("w", "width"));
        robin.commit(&reg, set("width", "12"));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert_eq!(parameters(&alex.data(&reg)), []);
    });
}

#[test]
fn a_parameter_renamed_twice_apart_takes_the_edits_of_both_writers() {
    let reg = modules::registry();
    both_orders(&bracket(&reg), &reg, |mut alex, mut robin| {
        let width = alex.commit(&reg, rename("w", "width"));
        let wide = robin.commit(&reg, rename("w", "wide"));
        robin.commit(&reg, set("wide", "12"));
        robin.commit(&reg, typed_depth("wide * 2"));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let kept = if width < wide { "width" } else { "wide" };
        let data = alex.data(&reg);
        assert_eq!(parameters(&data), named(&[(kept, "12")]));
        assert_eq!(depth_text(&data), Some(format!("{kept} * 2")));
        assert_eq!(
            lost(&alex, &reg),
            [(width.max(wide), json!({ "parameter": "w" }))]
        );
    });
}

#[test]
fn a_rename_onto_a_name_the_other_side_took_is_lost_and_its_edits_reach_the_parameter() {
    let reg = modules::registry();
    let mut base = bracket(&reg);
    base.commit(&reg, set("h", "3"));
    both_orders(&base, &reg, |mut alex, mut robin| {
        let of_w = alex.commit(&reg, rename("w", "width"));
        alex.commit(&reg, set("width", "11"));
        let of_h = robin.commit(&reg, rename("h", "width"));
        robin.commit(&reg, set("width", "4"));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let data = alex.data(&reg);
        let (kept, lost_rename) = if of_w < of_h {
            (named(&[("width", "11"), ("h", "4")]), (of_h, "h"))
        } else {
            (named(&[("w", "11"), ("width", "4")]), (of_w, "w"))
        };
        assert_eq!(parameters(&data), kept);
        assert_eq!(
            lost(&alex, &reg),
            [(lost_rename.0, json!({ "parameter": lost_rename.1 }))]
        );
        assert!(alex.items(&reg).is_empty());
    });
}

#[test]
fn the_same_rename_on_both_sides_loses_nothing() {
    let reg = modules::registry();
    both_orders(&bracket(&reg), &reg, |mut alex, mut robin| {
        alex.commit(&reg, rename("w", "width"));
        robin.commit(&reg, rename("w", "width"));
        robin.commit(&reg, set("width", "12"));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert_eq!(parameters(&alex.data(&reg)), named(&[("width", "12")]));
        assert!(alex.lost(&reg).is_empty());
    });
}

#[test]
fn a_parameter_added_under_a_name_the_other_side_renamed_to_gets_the_next_free_one() {
    let reg = modules::registry();
    let mut base = bracket(&reg);
    base.commit(&reg, set("h", "3"));
    both_orders(&base, &reg, |mut alex, mut robin| {
        let added = alex.commit(&reg, set("gap", "7"));
        let renamed = robin.commit(&reg, rename("h", "gap"));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let data = alex.data(&reg);
        if added < renamed {
            let kept = named(&[("w", "10"), ("h", "3"), ("gap", "7")]);
            assert_eq!(parameters(&data), kept);
            assert_eq!(lost(&alex, &reg), [(renamed, json!({ "parameter": "h" }))]);
        } else {
            let kept = named(&[("w", "10"), ("gap", "3"), ("gap_2", "7")]);
            assert_eq!(parameters(&data), kept);
            assert!(alex.lost(&reg).is_empty());
            assert_eq!(
                alex.reports(&reg),
                [ViewReport::NameNumbered {
                    entry: added,
                    data: alex.part,
                    asked: json!({ "parameter": "gap" }),
                    now: json!({ "parameter": "gap_2" }),
                }]
            );
        }
    });
}

#[test]
fn a_value_set_on_a_parameter_whose_creation_is_undone_waits_for_the_redo() {
    let reg = modules::registry();
    let mut alex = bracket(&reg);
    let mut robin = alex.fork(2);
    alex.commit(&reg, set("gap", "1"));
    robin.receive(&alex, &reg);
    let set_gap = robin.commit(&reg, set("gap", "5"));
    let again = robin.commit(&reg, set("gap", "6"));
    alex.project.undo_in(alex.part);
    sync(&mut [&mut alex, &mut robin], &reg);

    assert_alike(&alex, &robin, &reg);
    assert_eq!(parameters(&alex.data(&reg)), named(&[("w", "10")]));
    let gap = json!({ "parameter": "gap" });
    assert_eq!(lost(&alex, &reg), [(set_gap, gap.clone()), (again, gap)]);

    alex.project.redo_in(alex.part);
    sync(&mut [&mut alex, &mut robin], &reg);
    assert_alike(&alex, &robin, &reg);
    assert_eq!(
        parameters(&alex.data(&reg)),
        named(&[("w", "10"), ("gap", "6")])
    );
    assert!(alex.lost(&reg).is_empty());
}

const PATTERN: Uuid = Uuid::from_u128(200);

fn pattern(count: u32) -> SketchChange {
    SketchChange::SetPattern {
        id: PATTERN,
        pattern: SketchPattern {
            sources: vec![line(0), line(1), line(2), line(3)],
            kind: PatternKind::Circular {
                center: ORIGIN,
                count,
                angle: 1.0,
                spread: AngleSpread::Step,
            },
            mixed_ids: false,
        },
    }
}

/// Merges `edit` of an object of the sketch made by `make` with its `removal`, both ways, and
/// expects the sketch the removal alone leaves.
fn removal_wins(
    make: impl Fn(&Sketch) -> Vec<SketchChange>,
    edit: impl Fn(&Sketch) -> Vec<SketchChange>,
    removal: &[SketchChange],
    object: Uuid,
) {
    let reg = modules::registry();
    let mut base = peers::bracket_of(&reg, plain_rectangle());
    let made = make(&base.sketch(&reg));
    commit_all(&mut base, &reg, made.into_iter().map(sketch_edit));
    let mut alone = base.sketch(&reg);
    for change in removal {
        alone.apply_change(change.clone());
    }
    both_orders(&base, &reg, |mut alex, mut robin| {
        commit_all(&mut alex, &reg, removal.iter().cloned().map(sketch_edit));
        let changes = edit(&robin.sketch(&reg));
        let edited = commit_all(&mut robin, &reg, changes.into_iter().map(sketch_edit));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert_eq!(alex.sketch(&reg), alone);
        let object = json!({ "step": SKETCH, "sketch": object });
        assert!(
            lost(&alex, &reg).contains(&(edited, object)),
            "{:?}",
            alex.lost(&reg)
        );
    });
}

#[test]
fn a_sketch_pattern_deleted_apart_from_its_count_stays_gone() {
    removal_wins(
        |_| vec![pattern(3)],
        |_| vec![pattern(5)],
        &[SketchChange::DeletePattern { id: PATTERN }],
        PATTERN,
    );
}

#[test]
fn a_sketch_pattern_whose_source_went_apart_from_its_count_stays_gone() {
    let sources: Vec<SketchChange> = (0..4)
        .map(|i| SketchChange::DeleteEntity { id: line(i) })
        .collect();
    removal_wins(
        |_| vec![pattern(3)],
        |_| vec![pattern(5)],
        &sources,
        PATTERN,
    );
}

#[test]
fn a_polygon_deleted_apart_from_its_sides_stays_gone() {
    removal_wins(
        |_| hexagon(),
        |_| vec![polygon(8)],
        &[SketchChange::DeletePolygon { id: POLYGON }],
        POLYGON,
    );
}

#[test]
fn a_sketch_chamfer_deleted_apart_from_rounding_it_stays_gone_with_every_curve() {
    removal_wins(
        |sketch| corner_of(sketch, point(1), CornerSize::Equal(4.0)),
        |sketch| corner_of(sketch, point(1), CornerSize::Radius(3.0)),
        &[SketchChange::DeleteFillet { id: CORNER }],
        CORNER,
    );
}

/// The bracket with an unused sketch at the end.
fn with_tail(reg: &ModuleRegistry) -> (Peer, Uuid) {
    let mut base = bracket(reg);
    let tail = Uuid::from_u128(4);
    base.commit(reg, create(tail, "Sketch 2", plain_rectangle()));
    (base, tail)
}

#[test]
fn a_step_put_before_one_deleted_or_moved_apart_takes_its_place() {
    let reg = modules::registry();
    let (base, tail) = with_tail(&reg);
    let made = Uuid::from_u128(5);
    let ModelingTransaction::Create(mut before_fillet) =
        create(made, "Sketch 3", plain_rectangle())
    else {
        unreachable!("it creates a step");
    };
    before_fillet.before = Some(FILLET);
    let to_end = ModelingTransaction::Reorder(Reorder {
        id: FILLET,
        before: None,
        folder: None,
    });
    for (gone, args) in [(true, delete_step(FILLET)), (false, to_end)] {
        both_orders(&base, &reg, |mut alex, mut robin| {
            alex.commit(&reg, args.clone());
            robin.commit(&reg, ModelingTransaction::Create(before_fillet.clone()));
            sync(&mut [&mut alex, &mut robin], &reg);

            assert_alike(&alex, &robin, &reg);
            let mut left = vec![SKETCH, EXTRUDE, made, tail];
            if !gone {
                left.push(FILLET);
            }
            assert_eq!(steps(&alex, &reg), left);
            assert!(alex.lost(&reg).is_empty());
        });
    }
    both_orders(&base, &reg, |mut alex, mut robin| {
        alex.commit(&reg, delete_step(FILLET));
        robin.commit(
            &reg,
            ModelingTransaction::Reorder(Reorder {
                id: tail,
                before: Some(FILLET),
                folder: None,
            }),
        );
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert_eq!(steps(&alex, &reg), [SKETCH, EXTRUDE, tail]);
        assert!(alex.lost(&reg).is_empty());
    });
}

#[test]
fn a_step_put_before_one_deleted_apart_comes_before_what_its_deleter_put_there_after() {
    let reg = modules::registry();
    let new_step = |id: u128, before: Option<Uuid>| {
        let step = create(Uuid::from_u128(id), "Sketch", plain_rectangle());
        let ModelingTransaction::Create(mut step) = step else {
            unreachable!("it creates a step");
        };
        step.before = before;
        ModelingTransaction::Create(step)
    };
    let (later, apart) = (Uuid::from_u128(30), Uuid::from_u128(31));
    let (tailed, tail) = with_tail(&reg);
    for (base, next) in [(bracket(&reg), None), (tailed, Some(tail))] {
        both_orders(&base, &reg, |mut alex, mut robin| {
            alex.commit(&reg, delete_step(FILLET));
            alex.commit(&reg, new_step(30, next));
            robin.commit(&reg, new_step(31, Some(FILLET)));
            sync(&mut [&mut alex, &mut robin], &reg);

            assert_alike(&alex, &robin, &reg);
            let mut expected = vec![SKETCH, EXTRUDE, apart, later];
            expected.extend(next);
            assert_eq!(steps(&alex, &reg), expected);
        });
    }
}

#[test]
fn a_step_moved_and_built_on_in_one_entry_stays_where_that_entry_put_it() {
    let reg = modules::registry();
    let new = Uuid::from_u128(30);
    let (base, tail) = with_tail(&reg);
    let last = |id| {
        ModelingTransaction::Reorder(Reorder {
            id,
            before: None,
            folder: None,
        })
    };
    both_orders(&base, &reg, |mut alex, mut robin| {
        let step = create(new, "Sketch", plain_rectangle());
        let ModelingTransaction::Create(mut step) = step else {
            unreachable!("it creates a step");
        };
        step.before = Some(FILLET);
        commit_all(
            &mut alex,
            &reg,
            [last(FILLET), ModelingTransaction::Create(step)],
        );
        robin.commit(&reg, last(FILLET));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert_eq!(steps(&alex, &reg), [SKETCH, EXTRUDE, tail, new, FILLET]);
    });
}

#[test]
fn a_step_moved_away_goes_back_before_one_deleted_apart() {
    let reg = modules::registry();
    let (base, tail) = with_tail(&reg);
    let before = |step| {
        ModelingTransaction::Reorder(Reorder {
            id: tail,
            before: Some(step),
            folder: None,
        })
    };
    both_orders(&base, &reg, |mut alex, mut robin| {
        alex.commit(&reg, before(EXTRUDE));
        alex.commit(&reg, before(FILLET));
        robin.commit(&reg, delete_step(FILLET));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert_eq!(steps(&alex, &reg), [SKETCH, EXTRUDE, tail]);
    });
}

/// Each use of a name grows with it, so an edit full of uses would grow a thousandfold.
#[test]
fn an_edit_that_would_grow_past_what_a_peer_takes_names_its_parameters_as_gone() {
    let reg = modules::registry();
    let uses = |name: &str| vec![name; 1_000].join("+");
    let long = "x".repeat(modeling_module::expression::MAX_NAME);
    let mut ends = Vec::new();
    both_orders(&bracket(&reg), &reg, |mut alex, mut robin| {
        alex.commit(&reg, rename("w", &long));
        robin.commit(&reg, set("sum", &uses("w")));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let data = alex.data(&reg);
        let sum = data.parameters().iter().find(|p| p.name == "sum");
        ends.push(sum.unwrap().expression.text.clone());
    });
    // The rename that comes last changes nothing, as its own writer could not have made it.
    ends.sort();
    assert!(ends == [uses("w"), uses("w?")], "{:?}", ends[0].get(..20));
}

/// Marking the names as gone makes the text longer too.
#[test]
fn an_edit_as_long_as_a_peer_takes_does_not_grow_at_all() {
    let reg = modules::registry();
    let uses = |name: &str| vec![name; project::MAX_TEXT / 2].join("+");
    let mut ends = Vec::new();
    both_orders(&bracket(&reg), &reg, |mut alex, mut robin| {
        alex.commit(&reg, rename("w", "width"));
        robin.commit(&reg, set("sum", &uses("w")));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let data = alex.data(&reg);
        let sum = data.parameters().iter().find(|p| p.name == "sum");
        ends.push(sum.unwrap().expression.text.clone());
    });
    ends.sort();
    assert!(ends == [uses("?"), uses("w")], "{:?}", ends[0].get(..20));
}

/// The number a merge puts behind a taken name may take it past the bound of a name.
#[test]
fn a_peer_takes_the_longest_name_with_the_number_of_a_merge() {
    let reg = modules::registry();
    let long = "x".repeat(modeling_module::expression::MAX_NAME);
    both_orders(&bracket(&reg), &reg, |mut alex, mut robin| {
        alex.commit(&reg, set(&long, "1"));
        robin.commit(&reg, set(&long, "2"));
        sync(&mut [&mut alex, &mut robin], &reg);
        let counted = format!("{long}_2");
        alex.commit(&reg, set(&counted, "3"));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let data = robin.data(&reg);
        let numbered = data.parameters().iter().find(|p| p.name == counted);
        assert_eq!(numbered.unwrap().expression.text, "3");
    });
}

#[test]
fn an_edit_whose_own_entry_removes_what_it_edits_is_not_lost() {
    let reg = modules::registry();
    let deletes = |name: &str| ModelingTransaction::DeleteParameter {
        name: name.into(),
        value: Some("10".into()),
        settled: None,
    };
    both_orders(&bracket(&reg), &reg, |mut alex, mut robin| {
        let renames = ModelingTransaction::RenameParameter {
            from: "w".into(),
            to: "width".into(),
        };
        let named = ModelingTransaction::Rename(Rename {
            id: FILLET,
            new_name: "Edges".into(),
        });
        commit_all(
            &mut alex,
            &reg,
            [renames, deletes("width"), named, delete_step(FILLET)],
        );
        commit_all(&mut robin, &reg, [deletes("w"), delete_step(FILLET)]);
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert!(alex.lost(&reg).is_empty(), "{:?}", alex.lost(&reg));
    });
}

#[test]
fn undoing_the_creation_of_a_part_or_a_step_loses_none_of_its_own_edits() {
    let reg = modules::registry();
    let mut alex = bracket(&reg);
    let (document, _) = new_part(&mut alex, &reg, "/Plate");
    let view = alex.project.create_view(&reg).unwrap();
    let plate = view.open_document(document).unwrap().primary();
    let mut in_plate = Peer::open(alex.project, plate);
    let sketch = Uuid::from_u128(4);
    in_plate.commit(&reg, create(sketch, "Sketch 1", plain_rectangle()));
    in_plate.commit(
        &reg,
        ModelingTransaction::Rename(Rename {
            id: sketch,
            new_name: "Base".into(),
        }),
    );
    in_plate.project.undo();

    let view = in_plate.project.create_view(&reg).unwrap();
    assert!(view.open_document(document).is_none());
    assert_eq!(in_plate.lost(&reg), []);
}

#[test]
fn an_item_on_a_step_or_parameter_that_is_gone_closes() {
    let reg = modules::registry();
    both_orders(&bracket(&reg), &reg, |mut alex, mut robin| {
        alex.commit(&reg, depth(8.0));
        alex.commit(&reg, set("w", "11"));
        robin.commit(&reg, depth(12.0));
        robin.commit(&reg, set("w", "12"));
        sync(&mut [&mut alex, &mut robin], &reg);
        assert_eq!(alex.items(&reg).len(), 2);

        alex.commit(&reg, delete_step(EXTRUDE));
        alex.commit(&reg, rename("w", "width"));
        robin.receive(&alex, &reg);
        assert_alike(&alex, &robin, &reg);
        let items = alex.items(&reg);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].target, json!({ "parameter": "width" }));

        let first = items[0].alternatives[0].1.clone();
        alex.project.choose(&reg, &items[0], &first).unwrap();
        assert!(alex.items(&reg).is_empty());
        assert_eq!(parameters(&alex.data(&reg)).len(), 1);

        alex.commit(&reg, delete_parameter("width", None));
        assert!(alex.items(&reg).is_empty());
    });
}

#[test]
fn a_choice_is_stale_once_the_depth_changed_since_the_review_showed_it() {
    let reg = modules::registry();
    let mut alex = bracket(&reg);
    let mut robin = alex.fork(2);
    alex.commit(&reg, depth(8.0));
    robin.commit(&reg, depth(12.0));
    sync(&mut [&mut alex, &mut robin], &reg);
    let item = alex.items(&reg).remove(0);
    let current = item.current.clone().expect("the review shows the depth");
    assert!(item.alternatives.iter().any(|(_, value)| *value == current));
    alex.commit(&reg, depth(20.0));

    assert_eq!(
        alex.project.choose(&reg, &item, &current),
        Err(ChooseError::Stale)
    );
    let item = alex.items(&reg).remove(0);
    let keep = item.current.clone().unwrap();
    alex.project.choose(&reg, &item, &keep).unwrap();
    assert_eq!(peers::depth_of(&alex, &reg), 20.0);
    assert!(alex.items(&reg).is_empty());
}

#[test]
fn a_parameter_added_on_both_sides_with_one_value_needs_no_review() {
    let reg = modules::registry();
    both_orders(&bracket(&reg), &reg, |mut alex, mut robin| {
        alex.commit(&reg, set("gap", "2"));
        robin.commit(&reg, set("gap", "2"));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert!(alex.items(&reg).is_empty());
        assert_eq!(
            parameters(&alex.data(&reg)),
            named(&[("w", "10"), ("gap", "2")])
        );
    });
}

#[test]
fn lost_edits_of_one_entry_come_in_the_order_of_their_data() {
    let reg = modules::registry();
    let mut alex = bracket(&reg);
    let part = alex.part;
    let mut inline = Vec::new();
    arrange(&mut alex, &reg, |view, cb| {
        let owner = view.documents().next().unwrap();
        for _ in 0..6 {
            inline.push(DataId::from(owner.create_data::<ModelingModule>(cb)));
        }
    });
    inline.sort();
    let mut robin = alex.fork(2);
    robin.get_ahead_of(&alex, &reg);
    let view = alex.project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    for id in inline.iter().rev() {
        view.open_data_by_id::<ModelingModule>(*id)
            .unwrap()
            .apply_persistent(set("gap", "1"), &mut cb);
    }
    alex.project.apply_changes_in(cb, part, &reg).unwrap();
    arrange(&mut robin, &reg, |view, cb| {
        view.documents().next().unwrap().delete(cb);
    });
    alex.receive(&robin, &reg);

    let whole: Vec<_> = alex
        .lost(&reg)
        .into_iter()
        .filter(|lost| lost.object.is_null())
        .map(|lost| lost.data)
        .collect();
    assert_eq!(whole, inline);
}

fn place(peer: &Peer, reg: &ModuleRegistry, document: DocumentId) -> String {
    peer.path_of(reg, document).unwrap().to_string()
}

/// The bracket with a `Plate` in the folder `/Old` and one in `/Stuff`.
fn with_folders(reg: &ModuleRegistry) -> (Peer, DocumentId, DocumentId) {
    let mut base = bracket(reg);
    let (old, _) = new_part(&mut base, reg, "/Old/Plate");
    let (stuff, _) = new_part(&mut base, reg, "/Stuff/Plate");
    (base, old, stuff)
}

#[test]
fn folders_renamed_apart_to_one_name_number_what_they_share() {
    let reg = modules::registry();
    let (base, old, stuff) = with_folders(&reg);
    both_orders(&base, &reg, |mut alex, mut robin| {
        let of_old = arrange(&mut alex, &reg, |view, cb| {
            view.move_folder(cb, &path("/Old"), path("/Parts")).unwrap();
        });
        let of_stuff = arrange(&mut robin, &reg, |view, cb| {
            view.move_folder(cb, &path("/Stuff"), path("/Parts"))
                .unwrap();
        });
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let (first, second) = if of_old < of_stuff {
            (old, stuff)
        } else {
            (stuff, old)
        };
        assert_eq!(place(&alex, &reg, first), "/Parts/Plate");
        assert_eq!(place(&alex, &reg, second), "/Parts/Plate (2)");
        assert_eq!(alex.reports(&reg).len(), 1);
    });
}

#[test]
fn a_document_made_apart_where_a_renamed_folder_puts_one_gets_a_number() {
    let reg = modules::registry();
    let (base, old, _) = with_folders(&reg);
    both_orders(&base, &reg, |mut alex, mut robin| {
        let moved = arrange(&mut alex, &reg, |view, cb| {
            view.move_folder(cb, &path("/Old"), path("/Parts")).unwrap();
        });
        let (plate, made) = new_part(&mut robin, &reg, "/Parts/Plate");
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let (first, second) = if moved < made {
            (old, plate)
        } else {
            (plate, old)
        };
        assert_eq!(place(&alex, &reg, first), "/Parts/Plate");
        assert_eq!(place(&alex, &reg, second), "/Parts/Plate (2)");
        assert_eq!(alex.reports(&reg).len(), 1);
    });
}

#[test]
fn a_document_made_apart_in_a_folder_the_other_side_renamed_goes_along() {
    let reg = modules::registry();
    let (base, ..) = with_folders(&reg);
    both_orders(&base, &reg, |mut alex, mut robin| {
        arrange(&mut alex, &reg, |view, cb| {
            view.move_folder(cb, &path("/Old"), path("/Parts")).unwrap();
        });
        let (pin, _) = new_part(&mut robin, &reg, "/Old/Pin");
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert_eq!(place(&alex, &reg, pin), "/Parts/Pin");
        let folders = alex.project.create_view(&reg).unwrap().folders();
        assert_eq!(
            folders.into_iter().collect::<Vec<_>>(),
            [path("/Parts"), path("/Stuff")]
        );
        assert!(alex.reports(&reg).is_empty());
    });
}

#[test]
fn a_folder_moved_into_one_deleted_apart_leaves_its_documents_in_the_parent() {
    let reg = modules::registry();
    let (base, old, _) = with_folders(&reg);
    both_orders(&base, &reg, |mut alex, mut robin| {
        arrange(&mut alex, &reg, |view, cb| {
            view.delete_folder(cb, &path("/Stuff"));
        });
        arrange(&mut robin, &reg, |view, cb| {
            view.move_folder(cb, &path("/Old"), path("/Stuff/Old"))
                .unwrap();
        });
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert_eq!(place(&alex, &reg, old), "/Plate");
        assert!(alex.project.create_view(&reg).unwrap().folders().is_empty());
        assert_eq!(alex.reports(&reg).len(), 2, "the folder and its document");
    });
}

#[test]
fn a_folder_renamed_apart_from_its_delete_is_gone_with_what_the_delete_saw() {
    let reg = modules::registry();
    let (base, old, _) = with_folders(&reg);
    both_orders(&base, &reg, |mut alex, mut robin| {
        arrange(&mut alex, &reg, |view, cb| {
            view.delete_folder(cb, &path("/Old"));
        });
        arrange(&mut robin, &reg, |view, cb| {
            view.move_folder(cb, &path("/Old"), path("/Parts")).unwrap();
        });
        let (pin, _) = new_part(&mut robin, &reg, "/Parts/Pin");
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert_eq!(alex.path_of(&reg, old), None);
        assert_eq!(place(&alex, &reg, pin), "/Pin");
        let folders = alex.project.create_view(&reg).unwrap().folders();
        assert_eq!(folders.into_iter().collect::<Vec<_>>(), [path("/Stuff")]);
    });
}

#[test]
fn folders_moved_apart_into_each_other_keep_the_first_move() {
    let reg = modules::registry();
    let (base, old, stuff) = with_folders(&reg);
    both_orders(&base, &reg, |mut alex, mut robin| {
        let of_old = arrange(&mut alex, &reg, |view, cb| {
            view.move_folder(cb, &path("/Old"), path("/Stuff/Old"))
                .unwrap();
        });
        let of_stuff = arrange(&mut robin, &reg, |view, cb| {
            view.move_folder(cb, &path("/Stuff"), path("/Old/Stuff"))
                .unwrap();
        });
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let places = (place(&alex, &reg, old), place(&alex, &reg, stuff));
        if of_old < of_stuff {
            assert_eq!(places, ("/Stuff/Old/Plate".into(), "/Stuff/Plate".into()));
        } else {
            assert_eq!(places, ("/Old/Plate".into(), "/Old/Stuff/Plate".into()));
        }
        assert_eq!(alex.reports(&reg).len(), 1);
    });
}

#[test]
fn a_constraint_and_the_curve_it_holds_deleted_apart_leave_no_item() {
    let reg = modules::registry();
    let mut base = bracket(&reg);
    let length = Uuid::from_u128(140);
    base.commit(
        &reg,
        sketch_edit(SketchChange::AddConstraint {
            id: length,
            constraint: SketchConstraint::Distance {
                a: point(0),
                b: point(1),
                value: 40.0,
                axis: modeling_module::operation::sketch::DistanceAxis::Aligned,
            },
        }),
    );
    both_orders(&base, &reg, |mut alex, mut robin| {
        let value = |value| sketch_edit(SketchChange::SetConstraintValue { id: length, value });
        alex.commit(&reg, value(41.0));
        robin.commit(&reg, value(42.0));
        sync(&mut [&mut alex, &mut robin], &reg);
        assert_eq!(alex.items(&reg).len(), 1);
        alex.commit(
            &reg,
            sketch_edit(SketchChange::DeleteConstraint { id: length }),
        );
        assert!(alex.items(&reg).is_empty());
    });
}

#[test]
fn a_delete_does_not_reach_another_parameter_given_the_name_apart() {
    let reg = modules::registry();
    let mut base = bracket(&reg);
    base.commit(&reg, set("h", "3"));
    both_orders(&base, &reg, |mut alex, mut robin| {
        alex.commit(&reg, delete_parameter("w", None));
        alex.commit(&reg, rename("h", "w"));
        robin.commit(&reg, delete_parameter("w", None));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert_eq!(parameters(&alex.data(&reg)), named(&[("w", "3")]));
        assert!(alex.lost(&reg).is_empty());
    });
}

/// The peers of `base` after `alex` and `robin` wrote their entries apart, in every order of
/// their keys, each with the order as the writers of the entries.
fn every_order(
    base: &Peer,
    reg: &ModuleRegistry,
    alex: &[Vec<ModelingTransaction>],
    robin: &[Vec<ModelingTransaction>],
    mut case: impl FnMut(&Peer, &str),
) {
    let count = alex.len() + robin.len();
    for order in 0..1_u32 << count {
        if order.count_ones() as usize != robin.len() {
            continue;
        }
        let mut peers = [base.fork(1), base.fork(2)];
        let mut left = [alex.iter(), robin.iter()];
        let start = peers[0].clock().max(peers[1].clock());
        let mut named = String::new();
        for (clock, place) in (start + 1..).zip(0..count) {
            let writer = usize::from(order & (1 << place) != 0);
            peers[writer].reach(clock - 1, reg);
            let all = left[writer].next().unwrap().clone();
            assert_eq!(commit_all(&mut peers[writer], reg, all).lamport, clock);
            named += ["A", "R"][writer];
        }
        let [alex, robin] = &mut peers;
        sync(&mut [alex, robin], reg);
        assert_alike(alex, robin, reg);
        case(alex, &named);
    }
}

#[test]
fn a_new_parameter_under_a_name_its_writer_renamed_is_another_one() {
    let reg = modules::registry();
    let mut base = bracket(&reg);
    base.commit(&reg, typed_depth("w"));
    let alex = [vec![rename("w", "width")], vec![set("w", "1")]];
    let robin = [vec![rename("w", "wide")]];
    every_order(&base, &reg, &alex, &robin, |peer, order| {
        let kept = if order.starts_with('A') {
            "width"
        } else {
            "wide"
        };
        let data = peer.data(&reg);
        assert_eq!(
            parameters(&data),
            named(&[(kept, "10"), ("w", "1")]),
            "{order}"
        );
        assert_eq!(depth_text(&data).as_deref(), Some(kept), "{order}");
        assert_eq!(peer.lost(&reg).len(), 1, "{order}");
    });
}

#[test]
fn a_new_parameter_under_a_name_its_writer_deleted_is_another_one() {
    let reg = modules::registry();
    let base = bracket(&reg);
    let alex = [vec![delete_parameter("w", None)], vec![set("w", "99")]];
    for of_robin in [
        vec![rename("w", "wide")],
        vec![delete_parameter("w", None)],
        vec![set("w", "5")],
    ] {
        let robin = [of_robin.clone(), vec![typed_depth("w * 2")]];
        let robin = if matches!(of_robin[0], ModelingTransaction::SetParameter(_)) {
            &robin[..]
        } else {
            &robin[..1]
        };
        every_order(&base, &reg, &alex, robin, |peer, order| {
            assert_eq!(
                parameters(&peer.data(&reg)),
                named(&[("w", "99")]),
                "{order} {of_robin:?}"
            );
        });
    }
}

/// `to` receives what `from` wrote one entry at a time, `held` entries of its own later, and
/// shows after each what a replay from the start does.
fn receive_one_by_one(to: &mut Peer, from: &Peer, reg: &ModuleRegistry) {
    for entry in from.project.log() {
        to.project.receive(std::slice::from_ref(entry), reg);
        let shown = to.data(reg);
        assert_eq!(shown, to.snapshot().data(reg));
    }
}

/// The base after `count` more entries.
fn padded(base: &Peer, reg: &ModuleRegistry, count: u64) -> Peer {
    let mut base = base.fork(1);
    base.reach(base.clock() + count, reg);
    base
}

#[test]
fn a_name_given_apart_and_dropped_shows_alike_however_it_arrives() {
    let reg = modules::registry();
    let mut base = bracket(&reg);
    base.commit(&reg, set("h", "3"));
    for drop in [delete_parameter("width", None), rename("width", "broad")] {
        both_orders(&base, &reg, |mut alex, mut robin| {
            alex.commit(&reg, rename("h", "width"));
            robin.commit(&reg, set("width", "7"));
            robin.commit(&reg, drop.clone());
            receive_one_by_one(&mut alex, &robin, &reg);
            robin.receive(&alex, &reg);
            assert_alike(&alex, &robin, &reg);
        });
    }
}

#[test]
fn a_step_moved_once_it_is_gone_shows_alike_however_it_arrives() {
    let reg = modules::registry();
    let (base, tail) = with_tail(&reg);
    let ModelingTransaction::Create(mut new) = create(Uuid::from_u128(5), "N", plain_rectangle())
    else {
        unreachable!("it creates a step");
    };
    new.before = Some(FILLET);
    for pads in 0..16 {
        let base = padded(&base, &reg, pads);
        let (mut alex, mut robin) = (base.fork(1), base.fork(2));
        alex.commit(&reg, delete_step(FILLET));
        robin.reach(robin.clock() + 1, &reg);
        robin.commit(
            &reg,
            ModelingTransaction::Reorder(Reorder {
                id: FILLET,
                before: Some(EXTRUDE),
                folder: None,
            }),
        );
        robin.commit(&reg, ModelingTransaction::Create(new.clone()));
        receive_one_by_one(&mut alex, &robin, &reg);
        robin.receive(&alex, &reg);
        assert_alike(&alex, &robin, &reg);
        assert_eq!(steps(&alex, &reg), [SKETCH, new.id, EXTRUDE, tail]);
    }
}

/// Merges a sketch session of one entry, which edits an object of the sketch made by `make`,
/// draws a line and renames the sketch, with the `removal` of the object, both ways. Only the
/// object is gone.
fn session_outlives(
    make: impl Fn(&Sketch) -> Vec<SketchChange>,
    edit: impl Fn(&Sketch) -> Vec<SketchChange>,
    removal: &SketchChange,
    object: Uuid,
) {
    let reg = modules::registry();
    let mut base = peers::bracket_of(&reg, plain_rectangle());
    let made = make(&base.sketch(&reg));
    commit_all(&mut base, &reg, made.into_iter().map(sketch_edit));
    let drawn = [Uuid::from_u128(150), Uuid::from_u128(151)];
    let new_line = Uuid::from_u128(152);
    let at = |x: f64| SketchPoint {
        pos: Point2D::new(x, 60.0),
        fixed: false,
    };
    let drawing = [
        SketchChange::AddPoint {
            id: drawn[0],
            point: at(0.0),
        },
        SketchChange::AddPoint {
            id: drawn[1],
            point: at(10.0),
        },
        SketchChange::AddEntity {
            id: new_line,
            entity: SketchEntity::Line {
                start: drawn[0],
                end: drawn[1],
            },
        },
    ];
    let mut alone = base.sketch(&reg);
    alone.apply_change(removal.clone());
    for change in &drawing {
        alone.apply_change(change.clone());
    }
    both_orders(&base, &reg, |mut alex, mut robin| {
        alex.commit(&reg, sketch_edit(removal.clone()));
        let changes = edit(&robin.sketch(&reg));
        let session = changes.into_iter().chain(drawing.clone()).map(sketch_edit);
        let named = ModelingTransaction::Rename(Rename {
            id: SKETCH,
            new_name: "Outline".into(),
        });
        let session = commit_all(&mut robin, &reg, session.chain([named]));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert_eq!(alex.sketch(&reg), alone);
        assert_eq!(alex.data(&reg).steps()[0].name, "Outline");
        let object = json!({ "step": SKETCH, "sketch": object });
        let lost = lost(&alex, &reg);
        assert!(lost.contains(&(session, object)), "{lost:?}");
        let line = json!({ "step": SKETCH, "sketch": new_line });
        assert!(!lost.contains(&(session, line)), "{lost:?}");
    });
}

#[test]
fn a_sketch_session_that_edits_a_deleted_fillet_keeps_everything_else() {
    session_outlives(
        |sketch| corner_of(sketch, point(1), CornerSize::Radius(3.0)),
        |sketch| corner_of(sketch, point(1), CornerSize::Radius(5.0)),
        &SketchChange::DeleteFillet { id: CORNER },
        CORNER,
    );
}

#[test]
fn a_sketch_session_that_edits_a_deleted_pattern_keeps_everything_else() {
    session_outlives(
        |_| vec![pattern(3)],
        |_| vec![pattern(5)],
        &SketchChange::DeletePattern { id: PATTERN },
        PATTERN,
    );
}

#[test]
fn a_sketch_session_that_edits_a_deleted_polygon_keeps_everything_else() {
    session_outlives(
        |_| hexagon(),
        |_| vec![polygon(8)],
        &SketchChange::DeletePolygon { id: POLYGON },
        POLYGON,
    );
}

#[test]
fn a_sketch_session_drawn_on_a_deleted_point_keeps_everything_else() {
    let reg = modules::registry();
    let base = peers::bracket_of(&reg, plain_rectangle());
    let id = Uuid::from_u128;
    let (far, next) = (id(150), id(151));
    let (on_it, beside, set, held) = (id(160), id(161), line(2), id(170));
    let at = |x: f64| SketchPoint {
        pos: Point2D::new(x, 60.0),
        fixed: false,
    };
    let from = |start, end| SketchEntity::Line { start, end };
    let session = [
        SketchChange::AddPoint {
            id: far,
            point: at(0.0),
        },
        SketchChange::AddPoint {
            id: next,
            point: at(10.0),
        },
        SketchChange::AddEntity {
            id: on_it,
            entity: from(point(1), far),
        },
        SketchChange::AddEntity {
            id: beside,
            entity: from(far, next),
        },
        SketchChange::AddConstraint {
            id: held,
            constraint: SketchConstraint::Horizontal { line: on_it },
        },
        SketchChange::SetEntity {
            id: set,
            entity: from(point(1), point(3)),
        },
    ];
    let removal = [
        SketchChange::DeleteEntity { id: line(0) },
        SketchChange::DeleteEntity { id: line(1) },
        SketchChange::DeletePoint { id: point(1) },
    ];
    for at_once in [true, false] {
        both_orders(&base, &reg, |mut alex, mut robin| {
            commit_all(&mut alex, &reg, removal.clone().map(sketch_edit));
            if at_once {
                commit_all(&mut robin, &reg, session.clone().map(sketch_edit));
            } else {
                for change in session.clone() {
                    robin.commit(&reg, sketch_edit(change));
                }
            }
            sync(&mut [&mut alex, &mut robin], &reg);

            assert_alike(&alex, &robin, &reg);
            let sketch = alex.sketch(&reg);
            let curves: Vec<Uuid> = sketch.entities.iter().map(|(id, _)| *id).collect();
            assert_eq!(curves, [line(3), beside]);
            assert!(sketch.constraints.is_empty());
            let points: Vec<Uuid> = sketch.points.iter().map(|(id, _)| *id).collect();
            assert_eq!(points, [point(0), point(2), point(3), far, next]);
            let lost: BTreeSet<String> = (lost(&alex, &reg).into_iter())
                .map(|(_, object)| object["sketch"].to_string())
                .collect();
            let gone = [point(1), on_it, set];
            assert_eq!(lost, gone.map(|id| json!(id).to_string()).into());
        });
    }
}

/// Merges a line drawn from `corner`, which the changes of `make` add, with the `removal` of what
/// it belongs to, returning for each key order whether the line stays and whether its edit is
/// lost, the one with the deletion's key higher first.
fn line_drawn_on(make: &[SketchChange], corner: Uuid, removal: &SketchChange) -> Vec<(bool, bool)> {
    let reg = modules::registry();
    let mut base = peers::bracket_of(&reg, plain_rectangle());
    commit_all(&mut base, &reg, make.iter().cloned().map(sketch_edit));
    let has = base.sketch(&reg).point_position(corner).is_some();
    assert!(has, "the corner is there");
    let (end, drawn) = (Uuid::from_u128(150), Uuid::from_u128(160));
    let drawing = [
        SketchChange::AddPoint {
            id: end,
            point: SketchPoint {
                pos: Point2D::new(0.0, 60.0),
                fixed: false,
            },
        },
        SketchChange::AddEntity {
            id: drawn,
            entity: SketchEntity::Line { start: corner, end },
        },
    ];
    let mut shown = Vec::new();
    both_orders(&base, &reg, |mut alex, mut robin| {
        robin.commit(&reg, sketch_edit(removal.clone()));
        let session = commit_all(&mut alex, &reg, drawing.clone().map(sketch_edit));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let sketch = alex.sketch(&reg);
        let stays = sketch.entities.iter().any(|(id, _)| *id == drawn);
        assert_eq!(stays, sketch.point_position(corner).is_some());
        let lost = lost(&alex, &reg).iter().any(|(entry, _)| *entry == session);
        shown.push((stays, lost));
    });
    shown
}

#[test]
fn a_line_on_a_corner_of_a_polygon_deleted_apart_stays_or_is_a_lost_edit() {
    let corner = polygon_part(POLYGON, PolygonPart::Corner(2));
    let removal = SketchChange::DeletePolygon { id: POLYGON };
    let shown = line_drawn_on(&hexagon(), corner, &removal);
    assert_eq!(shown, [(true, false), (false, true)]);
}

#[test]
fn a_line_on_a_copy_of_a_pattern_deleted_apart_is_a_lost_edit() {
    let corner = copy_id(PATTERN, point(2), 1);
    let removal = SketchChange::DeletePattern { id: PATTERN };
    let shown = line_drawn_on(&[pattern(3)], corner, &removal);
    assert_eq!(shown, [(false, true); 2]);
}

#[test]
fn what_is_drawn_on_the_copy_of_a_corner_trimmed_off_apart_is_a_lost_edit() {
    let (bottom, right) = (line(0), point(1));
    let corner = copy_id(PATTERN, right, 1);
    let at = |x, y| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    };
    let [below, above, cutter, end, drawn, hold] =
        [150, 151, 152, 153, 154, 155].map(Uuid::from_u128);
    let make = |_: &Sketch| {
        let SketchChange::SetPattern { id, mut pattern } = pattern(3) else {
            unreachable!("it sets the pattern");
        };
        pattern.sources = vec![bottom];
        let line = SketchEntity::Line {
            start: below,
            end: above,
        };
        vec![
            SketchChange::AddPoint {
                id: below,
                point: at(20.0, -5.0),
            },
            SketchChange::AddPoint {
                id: above,
                point: at(20.0, 5.0),
            },
            SketchChange::AddEntity {
                id: cutter,
                entity: line,
            },
            SketchChange::SetPattern { id, pattern },
        ]
    };
    // The corner still ends the right side, so the trim deletes nothing itself.
    let trim = |sketch: &Sketch| {
        let mut ids = (160..).map(Uuid::from_u128);
        let next = || ids.next().unwrap();
        let changes = trim_changes(sketch, bottom, Point2D::new(30.0, 0.0), next).unwrap();
        let deletes = |change: &SketchChange| {
            matches!(
                change,
                SketchChange::DeletePoint { .. }
                    | SketchChange::DeleteEntity { .. }
                    | SketchChange::DeleteConstraint { .. }
            )
        };
        assert!(!changes.iter().any(deletes), "{changes:?}");
        changes
    };
    let line = |_: &Sketch| {
        let entity = SketchEntity::Line { start: corner, end };
        vec![
            SketchChange::AddPoint {
                id: end,
                point: at(0.0, 60.0),
            },
            SketchChange::AddEntity { id: drawn, entity },
        ]
    };
    let held = |_: &Sketch| {
        let constraint = SketchConstraint::Coincident {
            a: corner,
            b: point(2),
        };
        vec![SketchChange::AddConstraint {
            id: hold,
            constraint,
        }]
    };
    for edit in [&line as Draws, &held] {
        for (sketch, lost) in sketch_both_ways(make, trim, edit) {
            assert!(sketch.point_position(corner).is_none());
            let object = json!({ "step": SKETCH, "sketch": corner });
            assert!(lost.contains(&object), "{lost:?}");
        }
    }
}

#[test]
fn documents_named_with_a_large_number_get_a_number_of_their_own() {
    let reg = modules::registry();
    for (name, second) in [
        ("Housing (10002000300)", "/Housing (10002000301)"),
        (
            "Housing (18446744073709551615)",
            "/Housing (18446744073709551615) (2)",
        ),
    ] {
        both_orders(&bracket(&reg), &reg, |mut alex, mut robin| {
            let at = format!("/{name}");
            let (a, of_a) = new_part(&mut alex, &reg, &at);
            let (b, of_b) = new_part(&mut robin, &reg, &at);
            sync(&mut [&mut alex, &mut robin], &reg);

            assert_alike(&alex, &robin, &reg);
            let (first, later) = if of_a < of_b { (a, b) } else { (b, a) };
            assert_eq!(place(&alex, &reg, first), at);
            assert_eq!(place(&alex, &reg, later), second);
        });
    }
}

#[test]
fn a_document_without_a_name_is_refused_and_opens_as_untitled() {
    let reg = modules::registry();
    let (base, old, _) = with_folders(&reg);
    both_orders(&base, &reg, |mut alex, mut robin| {
        arrange(&mut alex, &reg, |view, cb| {
            view.delete_folder(cb, &path("/Old"));
            view.open_document(old).unwrap().delete(cb);
        });
        arrange(&mut robin, &reg, |view, cb| {
            view.open_document(old).unwrap().rename(cb, "");
        });
        let (pin, _) = new_part(&mut robin, &reg, "/Old/Pin");
        arrange(&mut robin, &reg, |view, cb| {
            view.open_document(pin).unwrap().rename(cb, "");
        });
        let written = robin.project.log().to_vec();
        assert_eq!(alex.project.receive(&written, &reg).refused, 2);
        alex.project.create_view(&reg).unwrap();

        robin.receive(&alex, &reg);
        assert_eq!(place(&robin, &reg, pin), "/Untitled");
    });
}

#[test]
fn a_folder_made_in_or_renamed_from_one_deleted_apart_is_reported() {
    let reg = modules::registry();
    let (base, old, stuff) = with_folders(&reg);
    both_orders(&base, &reg, |mut alex, mut robin| {
        arrange(&mut alex, &reg, |view, cb| {
            for document in [old, stuff] {
                view.open_document(document).unwrap().delete(cb);
            }
            view.delete_folder(cb, &path("/Old"));
            view.delete_folder(cb, &path("/Stuff"));
        });
        arrange(&mut robin, &reg, |view, cb| {
            view.create_folder(cb, path("/Old/Sub")).unwrap();
            view.move_folder(cb, &path("/Stuff"), path("/Parts"))
                .unwrap();
        });
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert!(alex.project.create_view(&reg).unwrap().folders().is_empty());
        assert_eq!(alex.reports(&reg).len(), 2, "{:?}", alex.reports(&reg));
    });
}

#[test]
fn a_corner_changed_apart_from_its_delete_ends_the_same_for_every_kind_of_corner() {
    let reg = modules::registry();
    let sizes = [
        CornerSize::Radius(3.0),
        CornerSize::Radius(5.0),
        CornerSize::Equal(4.0),
        CornerSize::TwoDistances(3.0, 5.0),
        CornerSize::DistanceAngle(4.0, 0.5),
    ];
    for made in sizes {
        let mut base = peers::bracket_of(&reg, plain_rectangle());
        let changes = corner_of(&base.sketch(&reg), point(1), made);
        commit_all(&mut base, &reg, changes.into_iter().map(sketch_edit));
        for changed in sizes {
            let mut shown = Vec::new();
            both_orders(&base, &reg, |mut alex, mut robin| {
                alex.commit(&reg, sketch_edit(SketchChange::DeleteFillet { id: CORNER }));
                let changes = corner_of(&robin.sketch(&reg), point(1), changed);
                commit_all(&mut robin, &reg, changes.into_iter().map(sketch_edit));
                sync(&mut [&mut alex, &mut robin], &reg);
                assert_alike(&alex, &robin, &reg);
                let mut sketch = alex.sketch(&reg);
                // A fillet turned into a chamfer leaves its center when it is deleted, also for
                // one writer.
                let used: Vec<Uuid> = sketch
                    .entities
                    .iter()
                    .flat_map(|(_, e)| e.points())
                    .collect();
                sketch.points.retain(|(id, _)| used.contains(id));
                shown.push(sketch);
            });
            assert_eq!(shown[0], shown[1], "{made:?} to {changed:?}");
        }
    }
}

#[test]
fn a_polygon_edited_apart_from_taking_control_of_it_keeps_what_control_kept() {
    for sides in [4, 8] {
        let [lower, higher] =
            sketch_both_ways(|_| hexagon(), take_control, |_| vec![polygon(sides)]);
        assert_eq!(lower, higher);
        let (sketch, lost) = lower;
        // Only what holds the sides that went is lost.
        assert_eq!(lost.is_empty(), sides > 6, "{lost:?}");
        assert!(sketch.polygons.is_empty());
        let drawn = |k| {
            let side = polygon_part(POLYGON, PolygonPart::Side(k));
            sketch.entities.iter().any(|(id, _)| *id == side)
        };
        assert_eq!((0..12).filter(|k| drawn(*k)).count(), sides as usize);
        // Equal sides and corners on the circle, for the sides both have.
        assert_eq!(sketch.constraints.len(), (sides.min(6) * 2 - 1) as usize);
    }
}

#[test]
fn a_side_deleted_after_taking_control_stays_deleted() {
    let without_one = |sketch: &Sketch| {
        let mut changes = take_control(sketch);
        let id = polygon_part(POLYGON, PolygonPart::Side(2));
        changes.push(SketchChange::DeleteEntity { id });
        changes
    };
    let [lower, higher] = sketch_both_ways(|_| hexagon(), without_one, |_| vec![polygon(8)]);
    assert_eq!(lower, higher);
    assert_eq!(
        lower.0.entities.len(),
        4 + 7 + 1,
        "seven sides and the circle"
    );
}

#[test]
fn a_fillet_edited_apart_from_taking_control_of_it_keeps_what_control_kept() {
    let release = |_: &Sketch| vec![SketchChange::ReleaseFillet { id: CORNER }];
    let [lower, higher] = sketch_both_ways(
        |sketch| corner_of(sketch, point(1), CornerSize::Radius(3.0)),
        release,
        |sketch| corner_of(sketch, point(1), CornerSize::Radius(5.0)),
    );
    assert_eq!(lower, higher);
    let (sketch, lost) = lower;
    assert!(lost.is_empty(), "{lost:?}");
    assert!(sketch.fillets.is_empty());
    assert_eq!(sketch.entities.len(), 5, "the arc stays");
    let held = |c: &SketchConstraint| matches!(c, SketchConstraint::Radius { value, .. } if (value - 5.0).abs() < 1e-9);
    assert!(sketch.constraints.iter().any(|(_, c)| held(c)));
    assert_eq!(sketch.constraints.len(), 3, "two tangents and the radius");
}

#[test]
fn a_fillet_edited_apart_from_deleting_a_curve_it_trims_leaves_the_arc_held() {
    let [lower, higher] = sketch_both_ways(
        |sketch| corner_of(sketch, point(1), CornerSize::Radius(3.0)),
        |_| vec![SketchChange::DeleteEntity { id: line(0) }],
        |sketch| corner_of(sketch, point(1), CornerSize::Radius(5.0)),
    );
    assert_eq!(lower, higher);
    let sketch = lower.0;
    assert_eq!(sketch.entities.len(), 4, "three lines and the arc");
    assert_eq!(sketch.constraints.len(), 2, "a tangent and the radius");
}

#[test]
fn a_fillet_one_side_deletes_goes_with_its_arc_though_the_other_deleted_a_curve_it_trims() {
    let two = |sketch: &Sketch| {
        let corners = [1, 2].map(|k| sketch.corner_at(point(k)).unwrap());
        fillet_changes(sketch, CORNER, &corners, CornerSize::Radius(3.0)).unwrap()
    };
    let one = |sketch: &Sketch| corner_of(sketch, point(1), CornerSize::Radius(3.0));
    let makes: [Draws; 2] = [&one, &two];
    for (corners, make) in makes.into_iter().enumerate() {
        for cut in [0, 1, 2] {
            let [lower, higher] = sketch_both_ways(
                make,
                |_| vec![SketchChange::DeleteEntity { id: line(cut) }],
                |_| vec![SketchChange::DeleteFillet { id: CORNER }],
            );
            assert_eq!(lower, higher, "{corners} {cut}");
            let (sketch, lost) = lower;
            assert_eq!(sketch.entities.len(), 3, "{corners} {cut}");
            assert!(sketch.constraints.is_empty(), "{corners} {cut}");
            assert!(lost.is_empty(), "{lost:?}");
        }
    }
}

#[test]
fn a_fillet_one_side_deletes_leaves_a_sharp_corner_though_the_other_deleted_its_arc() {
    let make = |sketch: &Sketch| corner_of(sketch, point(1), CornerSize::Radius(3.0));
    let shown = sketch_both_ways(
        make,
        |sketch| {
            let arc = sketch.fillet(CORNER).unwrap().corners[0].curve;
            vec![
                SketchChange::ReleaseFillet { id: CORNER },
                SketchChange::DeleteEntity { id: arc },
            ]
        },
        |_| vec![SketchChange::DeleteFillet { id: CORNER }],
    );
    // The center of the arc can stay as a point nothing uses.
    let [lower, higher] = shown.map(|(mut sketch, lost)| {
        let curves = sketch.entities.iter();
        let used: BTreeSet<Uuid> = curves.flat_map(|(_, curve)| curve.points()).collect();
        sketch.points.retain(|(id, _)| used.contains(id));
        (sketch, lost)
    });
    assert_eq!(lower, higher);
    assert_eq!(lower.0.points.len(), 4);
    assert_eq!(lower.0.entities.len(), 4);
}

#[test]
fn what_one_side_deletes_goes_though_the_other_took_control_of_it() {
    let hexagon_gone = sketch_both_ways(
        |_| hexagon(),
        take_control,
        |_| vec![SketchChange::DeletePolygon { id: POLYGON }],
    );
    let fillet_gone = sketch_both_ways(
        |sketch| corner_of(sketch, point(1), CornerSize::Radius(3.0)),
        |_| vec![SketchChange::ReleaseFillet { id: CORNER }],
        |_| vec![SketchChange::DeleteFillet { id: CORNER }],
    );
    // A corner of two points, which the fillet takes along once it is released.
    let two_points = |sketch: &Sketch| {
        let (own, end) = (Uuid::from_u128(140), point(2));
        let mut changes = vec![
            SketchChange::AddPoint {
                id: own,
                point: SketchPoint {
                    pos: sketch.point_position(point(1)).unwrap(),
                    fixed: false,
                },
            },
            SketchChange::SetEntity {
                id: line(1),
                entity: SketchEntity::Line { start: own, end },
            },
            SketchChange::AddConstraint {
                id: Uuid::from_u128(141),
                constraint: SketchConstraint::Coincident {
                    a: point(1),
                    b: own,
                },
            },
        ];
        let mut sketch = sketch.clone();
        for change in &changes {
            sketch.apply_change(change.clone());
        }
        changes.extend(corner_of(&sketch, point(1), CornerSize::Radius(3.0)));
        changes
    };
    let [lower, higher] = sketch_both_ways(
        two_points,
        |_| vec![SketchChange::ReleaseFillet { id: CORNER }],
        |_| vec![SketchChange::DeleteFillet { id: CORNER }],
    );
    assert_eq!(lower, higher);
    assert_eq!(lower.0.constraints.len(), 1, "the corner stays joined");
    for [lower, higher] in [hexagon_gone, fillet_gone] {
        assert_eq!(lower.0, higher.0);
        assert_eq!(lower.0.entities.len(), 4);
        assert!(lower.0.constraints.is_empty());
    }
}

#[test]
fn a_parameter_only_one_side_deleted_or_renamed_leaves_the_other_sides_of_that_name() {
    let reg = modules::registry();
    let base = bracket(&reg);
    let robin = [vec![set("gap", "5")], vec![typed_depth("gap")]];
    let alex = [
        vec![set("gap", "10")],
        vec![delete_parameter("gap", Some("(10 mm)"))],
    ];
    every_order(&base, &reg, &alex, &robin, |peer, order| {
        let data = peer.data(&reg);
        let shown = parameters(&data);
        assert_eq!(shown, named(&[("w", "10"), ("gap", "5")]), "{order}");
        assert_eq!(depth_text(&data).as_deref(), Some("gap"), "{order}");
        assert!(peer.lost(&reg).is_empty(), "{order}");
    });
    let alex = [
        vec![set("gap", "10"), typed_radius("gap / 5")],
        vec![rename("gap", "g")],
    ];
    every_order(&base, &reg, &alex, &robin, |peer, order| {
        let data = peer.data(&reg);
        let mut shown = parameters(&data);
        shown.sort();
        assert_eq!(
            shown,
            named(&[("g", "10"), ("gap", "5"), ("w", "10")]),
            "{order}"
        );
        assert_eq!(depth_text(&data).as_deref(), Some("gap"), "{order}");
        assert_eq!(radius_text(&data).as_deref(), Some("g / 5"), "{order}");
        assert!(peer.lost(&reg).is_empty(), "{order}");
    });
}

/// The value of each parameter without the clock pads, sorted.
fn values(peer: &Peer, reg: &ModuleRegistry) -> Vec<String> {
    let data = peer.data(reg);
    let mut values: Vec<_> = parameters(&data).into_iter().map(|(_, v)| v).collect();
    values.sort();
    values
}

#[test]
fn a_parameter_whose_name_is_taken_goes_on_under_the_next_free_one() {
    let reg = modules::registry();
    for (name, next, others) in [
        ("width", "width_2", &[][..]),
        ("width", "width_4", &["width_2", "width_3"]),
        ("width", "width_3", &["width_2", "width_4"]),
        ("width_2", "width_3", &[]),
        ("d_007", "d_007_2", &[]),
        ("n_18446744073709551615", "n_18446744073709551615_2", &[]),
    ] {
        let mut base = bracket(&reg);
        base.commit(&reg, set("h", "3"));
        for other in others {
            base.commit(&reg, set(other, "1"));
        }
        let alex = [vec![rename("h", name)]];
        let robin = [
            vec![set(name, "7")],
            vec![typed_depth(name)],
            vec![set(name, "9")],
        ];
        every_order(&base, &reg, &alex, &robin, |peer, order| {
            assert_eq!(resolved_depth(&peer.data(&reg)), Ok(9.0), "{order}");
            let first = order.starts_with('R');
            let of_robin = if first { name } else { next };
            assert_eq!(depth_text(&peer.data(&reg)).as_deref(), Some(of_robin));
            let shown = parameters(&peer.data(&reg));
            let renamed = if first { "h" } else { name };
            assert!(shown.contains(&(renamed.into(), "3".into())), "{shown:?}");
            assert_eq!(peer.lost(&reg).len(), usize::from(first), "{order}");
            assert_eq!(peer.reports(&reg).len(), usize::from(!first), "{order}");
        });
    }
}

#[test]
fn a_parameter_made_under_a_number_another_one_got_gets_the_next_one() {
    let reg = modules::registry();
    let mut base = bracket(&reg);
    base.commit(&reg, set("h", "3"));
    let alex = [
        vec![rename("h", "width")],
        vec![set("width_2", "1")],
        vec![typed_radius("width_2")],
    ];
    let robin = [vec![set("width", "7")], vec![typed_depth("width")]];
    every_order(&base, &reg, &alex, &robin, |peer, order| {
        assert_eq!(values(peer, &reg), ["1", "10", "3", "7"], "{order}");
        assert_eq!(resolved_depth(&peer.data(&reg)), Ok(7.0), "{order}");
        let data = peer.data(&reg);
        let of_radius = radius_text(&data).unwrap();
        assert!(
            parameters(&data).contains(&(of_radius, "1".into())),
            "{order}"
        );
    });
}

/// Alex, Robin and Carl once Alex renamed `h` to `width`, Robin added a `width` = 7 apart, which
/// is `width_2`, and typed it as the depth. Carl has seen both.
fn numbered(reg: &ModuleRegistry) -> [Peer; 3] {
    let mut base = bracket(reg);
    base.commit(reg, set("h", "3"));
    let (mut alex, mut robin) = (base.fork(1), base.fork(2));
    alex.commit(reg, rename("h", "width"));
    robin.get_ahead_of(&alex, reg);
    robin.commit(reg, set("width", "7"));
    robin.commit(reg, typed_depth("width"));
    alex.receive(&robin, reg);
    let carl = alex.fork(3);
    assert_eq!(depth_text(&carl.data(reg)).as_deref(), Some("width_2"));
    [alex, robin, carl]
}

#[test]
fn a_third_writer_who_saw_the_number_reaches_the_parameter_also_after_an_undo_of_what_took_the_name(
) {
    let reg = modules::registry();
    let w = ("w", "10");
    let cases = [
        (
            vec![set("width_2", "9"), typed_radius("width_2 / 9")],
            vec![w, ("width", "3"), ("width_2", "9")],
            vec![w, ("h", "3"), ("width", "9")],
            Ok(9.0),
        ),
        (
            vec![rename("width_2", "thick"), set("thick", "8")],
            vec![w, ("width", "3"), ("thick", "8")],
            vec![w, ("h", "3"), ("thick", "8")],
            Ok(8.0),
        ),
        (
            vec![delete_parameter("width_2", Some("(7 mm)"))],
            vec![w, ("width", "3")],
            vec![w, ("h", "3")],
            Ok(7.0),
        ),
    ];
    for (of_carl, shown, undone, depth) in cases {
        for carl_first in [false, true] {
            let [mut alex, mut robin, mut carl] = numbered(&reg);
            if carl_first {
                commit_all(&mut carl, &reg, of_carl.clone());
                sync(&mut [&mut alex, &mut robin, &mut carl], &reg);
            }
            let first = [alex.fork(4), robin.fork(5), carl.fork(6)];
            alex.project.undo_in(alex.part);
            if !carl_first {
                commit_all(&mut carl, &reg, of_carl.clone());
            }
            let [mut a, mut r, mut c] = first;
            a.receive(&carl, &reg);
            sync(&mut [&mut a, &mut r, &mut c], &reg);
            assert_alike(&a, &r, &reg);
            assert_eq!(parameters(&a.data(&reg)), named(&shown));
            assert_eq!(resolved_depth(&a.data(&reg)), depth);

            sync(&mut [&mut alex, &mut robin, &mut carl], &reg);
            assert_alike(&alex, &robin, &reg);
            assert_alike(&alex, &carl, &reg);
            assert_eq!(parameters(&alex.data(&reg)), named(&undone));
            assert_eq!(resolved_depth(&alex.data(&reg)), depth);
            assert!(alex.lost(&reg).is_empty(), "{:?}", alex.lost(&reg));

            alex.project.redo_in(alex.part);
            sync(&mut [&mut alex, &mut robin, &mut carl], &reg);
            assert_alike(&alex, &robin, &reg);
            assert_eq!(parameters(&alex.data(&reg)), named(&shown));
        }
    }
}

#[test]
fn an_added_parameter_gets_the_same_number_again_after_undo_and_redo() {
    let reg = modules::registry();
    let [mut alex, mut robin, mut carl] = numbered(&reg);
    robin.receive(&alex, &reg);
    let before = robin.data(&reg);
    robin.project.undo_in(robin.part);
    robin.project.undo_in(robin.part);
    sync(&mut [&mut alex, &mut robin, &mut carl], &reg);
    assert_alike(&alex, &robin, &reg);
    assert_eq!(
        parameters(&alex.data(&reg)),
        named(&[("w", "10"), ("width", "3")])
    );
    robin.project.redo_in(robin.part);
    // Somebody takes the number while the parameter is away.
    carl.commit(&reg, set("width_2", "5"));
    robin.project.redo_in(robin.part);
    sync(&mut [&mut alex, &mut robin, &mut carl], &reg);
    assert_alike(&alex, &robin, &reg);
    assert_alike(&alex, &carl, &reg);
    let mut with = parameters(&before);
    assert_eq!(with[2], ("width_2".into(), "7".into()));
    with.push(("width_3".into(), "5".into()));
    assert_eq!(parameters(&alex.data(&reg)), with);
    assert_eq!(resolved_depth(&alex.data(&reg)), Ok(7.0));
}

/// Alex, Robin and Carl once Alex added `gap` = 10 and Robin `gap` = 5 apart. Only Carl has seen
/// both, as one parameter.
fn one_gap(reg: &ModuleRegistry) -> [Peer; 3] {
    let base = bracket(reg);
    let (mut alex, mut robin) = (base.fork(1), base.fork(2));
    alex.commit(reg, set("gap", "10"));
    robin.get_ahead_of(&alex, reg);
    robin.commit(reg, set("gap", "5"));
    let mut carl = alex.fork(3);
    carl.receive(&robin, reg);
    assert_eq!(
        parameters(&carl.data(reg)),
        named(&[("w", "10"), ("gap", "5")])
    );
    [alex, robin, carl]
}

#[test]
fn a_writer_who_knew_both_as_one_reaches_both_once_they_part() {
    let reg = modules::registry();
    let w = ("w", "10");
    let ten = Some("(10 mm)");
    let cases = [
        (
            rename("gap", "g"),
            set("gap", "8"),
            vec![("g", "8"), ("gap", "8"), w],
        ),
        (
            rename("gap", "g"),
            delete_parameter("gap", Some("(5 mm)")),
            vec![w],
        ),
        (
            rename("gap", "g"),
            typed_depth("gap"),
            vec![("g", "10"), ("gap", "5"), w],
        ),
        (
            delete_parameter("gap", ten),
            set("gap", "8"),
            vec![("gap", "8"), w],
        ),
        (
            delete_parameter("gap", ten),
            typed_depth("gap"),
            vec![("gap", "5"), w],
        ),
    ];
    for (of_alex, of_carl, expected) in cases {
        for carl_higher in [false, true] {
            let [mut alex, mut robin, mut carl] = one_gap(&reg);
            if carl_higher {
                carl.reach(carl.clock() + 3, &reg);
            } else {
                alex.get_ahead_of(&carl, &reg);
            }
            alex.commit(&reg, of_alex.clone());
            carl.commit(&reg, of_carl.clone());
            sync(&mut [&mut alex, &mut robin, &mut carl], &reg);
            assert_alike(&alex, &robin, &reg);
            assert_alike(&alex, &carl, &reg);
            let mut shown = parameters(&alex.data(&reg));
            shown.sort();
            let case = format!("{of_alex:?} {of_carl:?} {carl_higher}");
            assert_eq!(shown, named(&expected), "{case}");
            if matches!(of_carl, ModelingTransaction::SetExpression { .. }) {
                assert_eq!(resolved_depth(&alex.data(&reg)), Ok(5.0), "{case}");
            }
        }
    }
}

#[test]
fn a_use_typed_by_who_knew_both_as_one_keeps_the_value_its_writer_saw() {
    let reg = modules::registry();
    let gap = || vec![typed_depth("gap")];
    // Carl saw the 5 of Robin, or the 8 Alex set after both. A number a deletion left is no text.
    for (alex_last, robin_does, alex_does, text, depth) in [
        (false, Some(rename("gap", "r")), None, Some("r"), 5.0),
        (false, None, Some(rename("gap", "g")), Some("gap"), 5.0),
        (
            false,
            Some(delete_parameter("gap", Some("(5 mm)"))),
            None,
            None,
            5.0,
        ),
        (
            false,
            None,
            Some(delete_parameter("gap", Some("(10 mm)"))),
            Some("gap"),
            5.0,
        ),
        (
            false,
            Some(rename("gap", "r")),
            Some(rename("gap", "g")),
            Some("r"),
            5.0,
        ),
        (true, Some(rename("gap", "r")), None, Some("gap"), 8.0),
        (true, None, Some(rename("gap", "g")), Some("g"), 8.0),
        (
            true,
            None,
            Some(delete_parameter("gap", Some("(8 mm)"))),
            None,
            8.0,
        ),
    ] {
        for carl_higher in [false, true] {
            let base = bracket(&reg);
            let (mut alex, mut robin) = (base.fork(1), base.fork(2));
            alex.commit(&reg, set("gap", "10"));
            robin.get_ahead_of(&alex, &reg);
            robin.commit(&reg, set("gap", "5"));
            if alex_last {
                alex.get_ahead_of(&robin, &reg);
                alex.commit(&reg, set("gap", "8"));
            }
            let mut carl = alex.fork(3);
            carl.receive(&robin, &reg);
            let clock = carl.clock() + 3;
            let write = |peer: &mut Peer, all: Vec<ModelingTransaction>, higher: bool| {
                peer.reach(clock + if higher { 3 } else { 0 }, &reg);
                commit_all(peer, &reg, all);
            };
            write(&mut carl, gap(), carl_higher);
            assert_eq!(resolved_depth(&carl.data(&reg)), Ok(depth));
            for (peer, does) in [(&mut robin, &robin_does), (&mut alex, &alex_does)] {
                if let Some(does) = does {
                    write(peer, vec![does.clone()], !carl_higher);
                }
            }
            sync(&mut [&mut alex, &mut robin, &mut carl], &reg);
            assert_alike(&alex, &robin, &reg);
            assert_alike(&alex, &carl, &reg);
            let data = alex.data(&reg);
            let case = format!("{robin_does:?} {alex_does:?} {carl_higher}");
            assert_eq!(resolved_depth(&data), Ok(depth), "{case}");
            assert_eq!(depth_text(&data).as_deref(), text, "{case}");
        }
    }
}

#[test]
fn a_parameter_renamed_and_back_is_one_with_the_other_of_its_name() {
    let reg = modules::registry();
    let base = bracket(&reg);
    let alex = [
        vec![set("gap", "10")],
        vec![rename("gap", "g")],
        vec![rename("g", "gap")],
    ];
    let robin = [vec![set("gap", "5")], vec![typed_depth("gap")]];
    every_order(&base, &reg, &alex, &robin, |peer, order| {
        let last = if order.rfind('A') < order.find('R') || order.starts_with('A') {
            "5"
        } else {
            "10"
        };
        let data = peer.data(&reg);
        assert_eq!(
            parameters(&data),
            named(&[("w", "10"), ("gap", last)]),
            "{order}"
        );
        assert_eq!(depth_text(&data).as_deref(), Some("gap"), "{order}");
    });
}

#[test]
fn a_sketch_settled_by_a_deletion_stands_so_though_the_other_side_has_the_name_too() {
    let reg = modules::registry();
    let width = Uuid::from_u128(130);
    let ModelingOperation::Sketch(mut sketch) = plain_rectangle() else {
        unreachable!("a rectangle is a sketch");
    };
    sketch.points[0].1.fixed = true;
    let constraint = SketchConstraint::Distance {
        a: point(0),
        b: point(1),
        value: 40.0,
        axis: DistanceAxis::Aligned,
    };
    sketch.constraints.push((width, constraint));
    let base = bracket_of(&reg, ModelingOperation::Sketch(sketch));
    let typed = ModelingTransaction::SetExpression {
        step_id: SKETCH,
        input: Input::Dimension(width),
        expression: Some(Expression::new("gap * 2", Units::default())),
        settled: None,
    };
    let robin = [vec![set("gap", "5")], vec![typed_depth("gap")]];
    let alex = [
        vec![set("gap", "10"), typed],
        vec![delete_parameter("gap", Some("(10 mm)"))],
    ];
    every_order(&base, &reg, &alex, &robin, |peer, order| {
        assert_eq!(
            parameters(&peer.data(&reg)),
            named(&[("w", "10"), ("gap", "5")]),
            "{order}"
        );
        let sketch = peer.sketch(&reg);
        let ends = [point(0), point(1)].map(|id| sketch.point_position(id).unwrap());
        let length = ends[0].distance(ends[1]);
        assert!((length - 20.0).abs() < 1e-6, "{order}: {length}");
    });
}

#[test]
fn a_use_seen_by_who_deleted_its_parameter_without_a_value_takes_the_next_of_that_name() {
    let reg = modules::registry();
    let mut base = bracket(&reg);
    base.commit(&reg, typed_depth("w * 2"));
    let alex = [vec![delete_parameter("w", None)], vec![set("w", "99")]];
    let robin = [vec![typed_radius("w / 5")]];
    every_order(&base, &reg, &alex, &robin, |peer, order| {
        assert_eq!(resolved_depth(&peer.data(&reg)), Ok(198.0), "{order}");
        let radius = radius_text(&peer.data(&reg));
        assert_eq!(radius.as_deref(), Some("w? / 5"), "{order}");
    });
}

#[test]
fn a_rename_or_deletion_of_a_name_no_parameter_has_does_nothing() {
    let reg = modules::registry();
    let mut base = bracket(&reg);
    base.commit(&reg, typed_depth("missing"));
    let before = base.data(&reg);
    base.commit(&reg, rename("missing", "width"));
    base.commit(&reg, delete_parameter("missing", Some("5")));
    assert_eq!(base.data(&reg), before);
}

#[test]
fn a_name_typed_apart_from_its_deletion_without_a_value_means_no_later_parameter() {
    let reg = modules::registry();
    let base = bracket(&reg);
    let alex = [vec![delete_parameter("w", None)], vec![set("w", "99")]];
    let robin = [vec![typed_depth("w * 2")]];
    every_order(&base, &reg, &alex, &robin, |peer, order| {
        let depth = resolved_depth(&peer.data(&reg));
        assert!(depth.is_err(), "{order}: {depth:?}");
    });
}

#[test]
fn a_use_of_a_parameter_whose_creation_is_undone_means_no_later_one_of_that_name() {
    let reg = modules::registry();
    let mut alex = bracket(&reg);
    let mut robin = alex.fork(2);
    alex.commit(&reg, set("gap", "1"));
    robin.receive(&alex, &reg);
    robin.commit(&reg, typed_depth("gap"));
    alex.project.undo_in(alex.part);
    let mut again = [alex.fork(3), robin.fork(4)];
    sync(&mut [&mut alex, &mut robin], &reg);
    assert_alike(&alex, &robin, &reg);
    let data = alex.data(&reg);
    assert_eq!(depth_text(&data).as_deref(), Some("gap?"));
    assert!(resolved_depth(&data).is_err());

    again[0].commit(&reg, set("gap", "99"));
    let [of_alex, of_robin] = &mut again;
    sync(&mut [&mut *of_alex, &mut *of_robin], &reg);
    assert_alike(of_alex, of_robin, &reg);
    let data = of_alex.data(&reg);
    assert!(parameters(&data).contains(&("gap".into(), "99".into())));
    assert_eq!(depth_text(&data).as_deref(), Some("gap?"));

    alex.project.redo_in(alex.part);
    sync(&mut [&mut alex, &mut robin], &reg);
    assert_alike(&alex, &robin, &reg);
    assert_eq!(resolved_depth(&alex.data(&reg)), Ok(1.0));
}

#[test]
fn a_text_with_a_name_that_is_gone_goes_on_following_its_other_names() {
    let reg = modules::registry();
    let mut base = bracket(&reg);
    base.commit(&reg, set("h", "3"));
    for (of_carl, expected) in [
        (rename("h", "height"), "gap? + height"),
        (delete_parameter("h", Some("(3 mm)")), "gap? + (3 mm)"),
    ] {
        for carl_higher in [false, true] {
            let mut alex = base.fork(1);
            let mut carl = base.fork(3);
            alex.commit(&reg, set("gap", "1"));
            let mut robin = alex.fork(2);
            let clock = alex.clock() + 2;
            robin.reach(if carl_higher { clock } else { clock + 3 }, &reg);
            robin.commit(&reg, typed_depth("gap + h"));
            alex.project.undo_in(alex.part);
            carl.reach(if carl_higher { clock + 3 } else { clock }, &reg);
            carl.commit(&reg, of_carl.clone());
            sync(&mut [&mut alex, &mut robin, &mut carl], &reg);
            assert_alike(&alex, &robin, &reg);
            assert_alike(&alex, &carl, &reg);
            let data = alex.data(&reg);
            assert_eq!(
                depth_text(&data).as_deref(),
                Some(expected),
                "{carl_higher}"
            );
        }
    }
}

/// The data of the copy of a document, once `peer` duplicates it to `path`.
fn duplicate(
    peer: &mut Peer,
    reg: &ModuleRegistry,
    document: DocumentId,
    to: &str,
) -> (DocumentId, DataId) {
    let copy = peer
        .project
        .duplicate_document(document, path(to), reg)
        .unwrap();
    let view = peer.project.create_view(reg).unwrap();
    (copy, view.open_document(copy).unwrap().primary())
}

#[test]
fn the_names_of_a_copy_of_an_undone_copy_do_not_depend_on_where_the_replay_started() {
    let reg = modules::registry();
    let base = bracket(&reg);
    let view = base.project.create_view(&reg).unwrap();
    let bracket = view.documents().next().unwrap().id;
    for pads in 0..16 {
        let mut alex = base.fork(1);
        let (copy, of_copy) = duplicate(&mut alex, &reg, bracket, "/Copy");
        let mut robin = alex.fork(2);
        let mut in_copy = Peer::open(alex.project, of_copy);
        in_copy.commit(&reg, set("w", "20"));
        robin.part = of_copy;
        robin.commit(&reg, rename("w", "width"));
        robin.receive(&in_copy, &reg);
        in_copy.project.undo();
        robin.reach(robin.clock() + pads, &reg);
        let (_, of_second) = duplicate(&mut robin, &reg, copy, "/Second");
        let shown = |peer: &Peer| {
            let view = peer.project.create_view(&reg).unwrap();
            let data = view.open_data_by_id::<ModelingModule>(of_second);
            data.map(|data| data.persistent.clone())
        };
        for entry in robin.project.log() {
            in_copy.project.receive(std::slice::from_ref(entry), &reg);
            assert_eq!(shown(&in_copy), shown(&in_copy.snapshot()), "{pads}");
        }
        robin.receive(&in_copy, &reg);
        for peer in [&mut in_copy, &mut robin] {
            peer.part = of_second;
            let fresh = peer.snapshot();
            assert_eq!(peer.data(&reg), fresh.data(&reg), "{pads}");
            let shown = parameters(&peer.data(&reg));
            assert_eq!(shown, named(&[("width", "20")]), "{pads}");
        }
    }
}

#[test]
fn a_polygon_edited_before_and_after_the_other_side_took_control_of_it_has_the_last_sides() {
    let reg = modules::registry();
    let mut base = bracket_of(&reg, plain_rectangle());
    commit_all(&mut base, &reg, hexagon().into_iter().map(sketch_edit));
    both_orders(&base, &reg, |alex, robin| {
        for (first, last) in [(4, 5), (8, 7)] {
            let (mut alex, mut robin) = (alex.fork(1), robin.fork(2));
            robin.commit(&reg, sketch_edit(polygon(first)));
            alex.reach(robin.clock(), &reg);
            let changes = take_control(&alex.sketch(&reg));
            commit_all(&mut alex, &reg, changes.into_iter().map(sketch_edit));
            robin.reach(alex.clock(), &reg);
            robin.commit(&reg, sketch_edit(polygon(last)));
            sync(&mut [&mut alex, &mut robin], &reg);
            assert_alike(&alex, &robin, &reg);
            assert_eq!(sides(&alex.sketch(&reg)), last, "{first}");
        }
    });
}

#[test]
fn sides_set_before_taking_control_are_lost_with_a_polygon_the_other_side_deletes() {
    let reg = modules::registry();
    let mut base = bracket_of(&reg, plain_rectangle());
    commit_all(&mut base, &reg, hexagon().into_iter().map(sketch_edit));
    both_orders(&base, &reg, |mut alex, mut robin| {
        alex.commit(
            &reg,
            sketch_edit(SketchChange::DeletePolygon { id: POLYGON }),
        );
        let set = robin.commit(&reg, sketch_edit(polygon(5)));
        let changes = take_control(&robin.sketch(&reg));
        commit_all(&mut robin, &reg, changes.into_iter().map(sketch_edit));
        sync(&mut [&mut alex, &mut robin], &reg);
        assert_alike(&alex, &robin, &reg);
        assert_eq!(sides(&alex.sketch(&reg)), 0);
        let polygon = json!({"step": SKETCH, "sketch": POLYGON});
        assert!(lost(&alex, &reg).contains(&(set, polygon)));
    });
}

/// How many sides of the polygon the sketch draws.
fn sides(sketch: &Sketch) -> u32 {
    let side = |k| polygon_part(POLYGON, PolygonPart::Side(k));
    let drawn = |k: &u32| sketch.entities.iter().any(|(id, _)| *id == side(*k));
    (0..20).filter(drawn).count().try_into().unwrap()
}

#[test]
fn a_review_shows_the_length_of_the_other_side_of_an_arm_two_writers_typed() {
    let reg = modules::registry();
    let mut base = bracket(&reg);
    let [spline, arm, length] = [150, 151, 152].map(Uuid::from_u128);
    let through = (0..3).map(|n| SplinePoint::new(point(n))).collect();
    let made = [
        SketchChange::AddEntity {
            id: spline,
            entity: SketchEntity::Spline {
                through,
                closed: false,
            },
        },
        SketchChange::AddPoint {
            id: arm,
            point: SketchPoint {
                pos: Point2D::new(47.0, 9.0),
                fixed: false,
            },
        },
        SketchChange::SetSplineHandle {
            entity: spline,
            point: point(1),
            handle: Some(arm),
            back: Some(4.0),
        },
        SketchChange::AddConstraint {
            id: length,
            constraint: SketchConstraint::ArmLength { arm, value: 4.0 },
        },
    ];
    commit_all(&mut base, &reg, made.into_iter().map(sketch_edit));
    both_orders(&base, &reg, |mut alex, mut robin| {
        let value = |value| sketch_edit(SketchChange::SetConstraintValue { id: length, value });
        alex.commit(&reg, value(5.0));
        robin.commit(&reg, value(6.0));
        sync(&mut [&mut alex, &mut robin], &reg);
        let item = alex.items(&reg).remove(0);
        let current = item.current.clone().expect("the review shows the length");
        let sketch = alex.sketch(&reg);
        let side = sketch.other_side(arm).expect("the arm is there").length;
        assert_eq!(current, json!(side));
        alex.project.choose(&reg, &item, &current).unwrap();
        assert!(alex.items(&reg).is_empty());
    });
}

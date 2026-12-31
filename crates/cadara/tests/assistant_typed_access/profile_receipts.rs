//! History has only the writes and the state they saw. A batch marker
//! alone must not make malformed geometry eligible for Revert.
use super::{
    id, profiles, rail, revert, rod, Error, Feature, Fixture, Input, ModelingChange,
    ModelingModule, Parameter, Point2D, PolygonFit, RoundProfile, Sketch, SketchEntity, Sweep,
    SweepChange, Tx, UserId, Window,
};
use modeling_module::{
    operation::{
        sketch::SketchChange,
        sketch_polygon::{polygon_part, PolygonPart, SketchPolygon},
        sketch_spline::SplinePoint,
        sweep::SweepOrientation,
    },
    persistent_data::Create,
};
use project::{ChangeBuilder, DataId, LogPayload, ProjectSource};
use serde_json::json;
use uuid::Uuid;

pub(super) fn refuse_marked(f: &Fixture, data: DataId, tx: Tx) {
    refuse_writes(f, data, Uuid::new_v4(), [tx]);
}

fn refuse_writes(f: &Fixture, data: DataId, request: Uuid, writes: impl IntoIterator<Item = Tx>) {
    let author = revert::typed_author(f.project().uuid(), f.project().current_branch(), request);
    let mut w = Window::new(f.project().fork_replica(author));
    let mut cb = ChangeBuilder::from(&w.project);
    let before = f.view();
    let part = before.open_data_by_id::<ModelingModule>(data).unwrap();
    for tx in writes {
        part.apply_persistent(tx, &mut cb);
    }
    w.project.apply_changes(cb, &modules::registry()).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    let len = w.project.log_len();
    assert!(!revert::committed(&w.project, request));
    assert_eq!(w.undo_batch(key), Err(Error::Denied));
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn marked_sweeps_cannot_invent_inputs_or_hide_an_option_or_an_extra_edit() {
    let mut f = Fixture::new();
    let (_, data) = f.document::<ModelingModule>();
    f.step(data, 1, Feature::Sketch(rail()));
    for sweep in [
        Sweep {
            chain: true,
            ..rod()
        },
        Sweep {
            path: vec![id(20), id(20)],
            ..rod()
        },
        Sweep {
            path: vec![id(11)],
            ..rod()
        },
        Sweep {
            path_sketch: id(99),
            ..rod()
        },
        Sweep {
            profile_sketch: id(1),
            ..rod()
        },
        Sweep {
            round: Some(RoundProfile {
                diameter: 2.,
                wall: Some(1.),
            }),
            ..rod()
        },
        Sweep {
            orientation: SweepOrientation::Parallel,
            ..rod()
        },
        Sweep { twist: 1., ..rod() },
        Sweep {
            start_on_profile: false,
            ..rod()
        },
    ] {
        refuse_marked(
            &f,
            data,
            Tx::Create(Create {
                id: id(2),
                name: "Tube".into(),
                operation: Feature::Sweep(sweep),
                joins_touching: true,
                before: None,
                folder: None,
                part_number: Some(1),
            }),
        );
    }
    f.step(data, 2, Feature::Sweep(rod()));
    for change in [
        SweepChange::SetRound(Some(RoundProfile {
            diameter: 3.,
            wall: Some(0.5),
        })),
        SweepChange::SetRound(Some(RoundProfile {
            diameter: 3.,
            wall: None,
        })),
        SweepChange::SetChain(true),
        SweepChange::SetPathSketch(id(10)),
    ] {
        refuse_marked(
            &f,
            data,
            Tx::Edit {
                step_id: id(2),
                change: ModelingChange::Sweep(change),
            },
        );
    }
}

#[test]
fn a_marker_cannot_replace_a_polygon_or_add_a_spline_with_handles_or_missing_points() {
    let mut f = Fixture::new();
    let (_, data) = f.document::<ModelingModule>();
    f.step(data, 1, Feature::Sketch(rail()));
    let spline = |points: &[u128], arm| {
        let mut through = points
            .iter()
            .map(|n| SplinePoint::new(id(*n)))
            .collect::<Vec<_>>();
        through[0].handle = arm;
        SketchChange::AddEntity {
            id: id(90),
            entity: SketchEntity::Spline {
                through,
                closed: false,
            },
        }
    };
    for change in [
        SketchChange::SetPolygon {
            id: id(91),
            polygon: SketchPolygon {
                center: polygon_part(id(91), PolygonPart::Center),
                sides: 6,
                fit: PolygonFit::Inscribed,
            },
        },
        SketchChange::SetPolygon {
            id: id(92),
            polygon: SketchPolygon {
                center: id(10),
                sides: 33,
                fit: PolygonFit::Circumscribed,
            },
        },
        spline(&[10, 11, 12], Some(id(12))),
        spline(&[10, 11, 11], None),
        spline(&[10, 11, 99], None),
        spline(&[10, 12], None),
        SketchChange::SetSplineHandle {
            entity: id(90),
            point: id(10),
            handle: Some(id(11)),
            back: Some(1.),
        },
        SketchChange::AddSplinePoint {
            entity: id(90),
            between: [Some(id(12)), None],
            point: SplinePoint::new(id(11)),
        },
    ] {
        refuse_marked(
            &f,
            data,
            Tx::Edit {
                step_id: id(1),
                change: ModelingChange::Sketch(change),
            },
        );
    }
}

#[test]
fn saved_profile_receipts_need_the_whole_outline_and_matching_dimensions() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    f.step(data, 1, Feature::Sketch(Sketch::default()));
    f.part_change(data, Tx::SetParameter(Parameter::new("span", "12 mm")));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let request = Uuid::new_v4();
    w.batch(doc.uuid(), &profiles(doc.uuid()), false, request)
        .unwrap();
    let LogPayload::Changes(writes) = w.project.log().last().unwrap().payload() else {
        panic!()
    };
    let original: Vec<_> = writes
        .iter()
        .map(|write| write.transaction::<ModelingModule>().unwrap().1.clone())
        .collect();
    let refuse = |writes: Vec<Tx>| refuse_writes(&f, data, request, writes);
    let mut tested = 0;
    for i in 0..original.len() {
        let mut altered = original.clone();
        match &mut altered[i] {
            Tx::Edit {
                change: ModelingChange::Sketch(SketchChange::AddPoint { id: point, .. }),
                ..
            } => *point = id(100),
            Tx::Edit {
                change: ModelingChange::Sketch(SketchChange::SetPolygon { polygon, .. }),
                ..
            } => {
                polygon.fit = PolygonFit::Inscribed;
            }
            Tx::Edit {
                change:
                    ModelingChange::Sketch(SketchChange::AddEntity {
                        entity: SketchEntity::Arc { start, end, .. },
                        ..
                    }),
                ..
            } => {
                std::mem::swap(start, end);
            }
            Tx::SetExpression {
                expression: Some(formula),
                ..
            } => formula.text = "span * 3".into(),
            _ => continue,
        }
        refuse(altered);
        tested += 1;
    }
    // Both polygon points, all six slot points, the polygon, both arcs and three formulas.
    assert_eq!(tested, 14);
    let mut missing_end = original.clone();
    missing_end.remove(
        missing_end
            .iter()
            .position(|tx| {
                matches!(
                    tx,
                    Tx::Edit {
                        change: ModelingChange::Sketch(SketchChange::AddEntity {
                            entity: SketchEntity::Arc { .. },
                            ..
                        }),
                        ..
                    }
                )
            })
            .unwrap(),
    );
    refuse(missing_end);
    let Tx::Edit {
        change: ModelingChange::Sketch(SketchChange::AddPoint { id: center, .. }),
        ..
    } = &original[0]
    else {
        panic!()
    };
    for (point, x) in [(id(100), 1.), (*center, 1_000_001.)] {
        let mut mixed = original.clone();
        mixed.push(Tx::Edit {
            step_id: id(1),
            change: ModelingChange::Sketch(SketchChange::MovePoint {
                id: point,
                pos: Point2D::new(x, 5.),
            }),
        });
        refuse(mixed);
    }
}

#[test]
fn a_profile_can_follow_existing_copies_only_at_the_resolved_count() {
    use modeling_module::{
        expression::{Expression, Units},
        operation::{
            sketch::Y_AXIS,
            sketch_pattern::{PatternKind, PatternRow, PatternValue, SketchPattern},
            Operation,
        },
    };

    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let copies = |count| SketchChange::SetPattern {
        id: id(21),
        pattern: SketchPattern::new(
            vec![id(20)],
            PatternKind::Linear {
                first: PatternRow {
                    direction: Y_AXIS,
                    spacing: 10.,
                    count,
                },
                second: None,
            },
        ),
    };
    let mut sketch = rail();
    sketch.apply_change(copies(2));
    f.part_change(data, Tx::SetParameter(Parameter::new("quantity", "3")));
    f.step(data, 1, Feature::Sketch(sketch));
    f.part_change(
        data,
        Tx::SetExpression {
            step_id: id(1),
            input: Input::SketchPattern {
                pattern: id(21),
                value: PatternValue::Count,
            },
            expression: Some(Expression::new("quantity", Units::default())),
            settled: None,
        },
    );
    refuse_marked(
        &f,
        data,
        Tx::Edit {
            step_id: id(1),
            change: ModelingChange::Sketch(copies(4)),
        },
    );
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"sketch_edit","document":doc,"edit":{
        "action":"slot","sketch":id(1),"x_mm":0,"y_mm":50,
        "spacing_mm":6,"width_mm":2,"vertical":true}}]);
    let request = Uuid::new_v4();
    w.batch(doc.uuid(), &ops, false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    let now = w.view();
    let current = now.open_data_by_id::<ModelingModule>(data).unwrap();
    let Feature::Sketch(stored) = &current.persistent.steps()[0].operation else {
        panic!()
    };
    let SketchChange::SetPattern { pattern, .. } = copies(3) else {
        panic!()
    };
    assert_eq!(stored.pattern(id(21)), Some(&pattern));
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent,
        f.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent
    );
}

#[test]
fn a_linked_coordinate_clear_must_follow_its_own_axis_snap() {
    use modeling_module::{
        expression::{Expression, Units},
        operation::sketch::{DistanceAxis, SketchConstraint as C, SketchPoint, ORIGIN},
    };

    let mut f = Fixture::new();
    let (_, data) = f.document::<ModelingModule>();
    let point = id(10);
    let target = id(30);
    let sketch = Sketch {
        points: vec![(
            point,
            SketchPoint {
                pos: Point2D::new(12., 0.),
                fixed: false,
            },
        )],
        constraints: vec![(
            target,
            C::Distance {
                a: ORIGIN,
                b: point,
                value: 12.,
                axis: DistanceAxis::Horizontal,
            },
        )],
        ..Sketch::default()
    };
    f.step(data, 1, Feature::Sketch(sketch));
    f.part_change(data, Tx::SetParameter(Parameter::new("span", "12 mm")));
    let clear = |constraint, expression| Tx::SetExpression {
        step_id: id(1),
        input: Input::Dimension(constraint),
        expression,
        settled: None,
    };
    let formula = Expression::new("span", Units::default());
    f.part_change(data, clear(target, Some(formula.clone())));
    let edit = |change| Tx::Edit {
        step_id: id(1),
        change: ModelingChange::Sketch(change),
    };
    let replace = |constraint| {
        edit(SketchChange::SetConstraint {
            id: target,
            constraint,
        })
    };
    let snap = replace(C::VerticalPoints {
        a: point,
        b: ORIGIN,
    });
    let mark = edit(SketchChange::SetAutomatic {
        id: target,
        snapped: Some(point),
    });
    let remove = clear(target, None);
    for changes in [
        vec![snap.clone(), remove.clone()],
        vec![snap.clone(), mark.clone()],
        vec![
            replace(C::HorizontalPoints {
                a: point,
                b: ORIGIN,
            }),
            mark.clone(),
            remove.clone(),
        ],
        vec![snap.clone(), mark.clone(), clear(id(31), None)],
        vec![snap.clone(), mark.clone(), clear(target, Some(formula))],
        vec![snap, mark, remove.clone(), remove],
    ] {
        refuse_writes(&f, data, Uuid::new_v4(), changes);
    }
}

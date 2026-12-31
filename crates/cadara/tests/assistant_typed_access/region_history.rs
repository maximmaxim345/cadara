//! Changes to an older or later feature can take a dependency on the
//! batch, including through a formula made after the batch itself.
use super::{
    canonical, command, fixture, id, picks, refuse_marked, Create, Error, ExtrudeChange,
    ExtrudeExtent, Feature, ModelingChange, ModelingModule, RegionSelection, RevolveChange, Tx,
    UserId, Window,
};
use modeling_module::{
    expression::{Expression, Parameter, Units},
    number::Input,
    operation::{
        extrude::{Extrude, ExtrudeMode},
        pattern::{Axis, AxisRef, WorldAxis},
        revolve::Revolve,
        sketch::Point2D,
    },
    profile::build_profile,
};
use module::DataSection;
use occara::shape::Shape;
use project::LogPayload;
use serde_json::json;
use uuid::Uuid;

fn original() -> Feature {
    Feature::Extrude(Extrude {
        sketch_id: id(1),
        extent: ExtrudeExtent::Blind { depth: 4. },
        ..Extrude::default()
    })
}

fn repick(regions: RegionSelection) -> Tx {
    Tx::Edit {
        step_id: id(3),
        change: ModelingChange::Extrude(ExtrudeChange::SetRegions(regions)),
    }
}

#[test]
fn reverting_only_a_sketch_name_preserves_a_designers_repick() {
    let (mut f, doc, data) = fixture();
    f.step(data, 3, original());
    let initial = f.view();
    let part = initial.open_data_by_id::<ModelingModule>(data).unwrap();
    let mut expected = part.persistent.clone();
    expected.apply(repick(canonical()));
    for pending in [false, true] {
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let rename = json!([{"op":"part_edit","document":doc,"edit":{
            "action":"rename","step":id(1),"name":"Profiles"}}]);
        w.batch(doc, &rename, false, Uuid::new_v4()).unwrap();
        let key = w.project.log().last().unwrap().key();
        w.manual(&part, repick(canonical()));
        if pending {
            w.project.undo();
        }
        w.undo_batch(key).unwrap();
        if pending {
            w.project.redo();
        }
        w.check_manual_undo(&part, &expected);
    }
}

#[test]
fn a_whole_sketch_receipt_needs_the_actual_sketch_and_next_number() {
    let (f, doc, data) = fixture();
    for action in ["extrude", "revolve"] {
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let ops = json!([command(doc, action, None)]);
        w.batch(doc, &ops, false, Uuid::new_v4()).unwrap();
        let LogPayload::Changes(changes) = w.project.log().last().unwrap().payload() else {
            panic!()
        };
        let (_, Tx::Create(created)) = changes[0].transaction::<ModelingModule>().unwrap() else {
            panic!()
        };
        let mut missing = created.clone();
        match &mut missing.operation {
            Feature::Extrude(e) => e.sketch_id = id(999),
            Feature::Revolve(r) => r.sketch_id = id(999),
            _ => panic!(),
        }
        refuse_marked(&f, data, Tx::Create(missing));
        let mut wrong = created.clone();
        wrong.part_number = Some(2);
        refuse_marked(&f, data, Tx::Create(wrong));
    }
}

#[test]
fn a_pending_face_end_face_or_axis_pick_needs_the_selected_solid() {
    let (f, doc, data) = fixture();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let selection = picks(&mut w, doc);
    let ops = json!([command(doc, "extrude", Some(&selection))]);
    w.batch(doc, &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    let now = w.view();
    let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
    let model = part.persistent.build();
    let cap = model
        .shape
        .faces()
        .filter_map(|f| model.names.reference(&Shape::from_face(&f), &model.shape))
        .find(|r| (r.fingerprint.centroid[2] - 4.).abs() < 1e-6)
        .unwrap();
    let mut results = Vec::new();
    for change in [
        ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::UpToFace(Box::new(
            cap.clone(),
        )))),
        ModelingChange::Extrude(ExtrudeChange::SetFaces(vec![cap.clone()])),
        ModelingChange::Revolve(RevolveChange::SetAxis(Some(Axis::picked(AxisRef::Face(
            Box::new(cap),
        ))))),
    ] {
        let mut later = Window::new(w.project.fork_replica(UserId::new()));
        let operation = if matches!(change, ModelingChange::Revolve(_)) {
            Feature::Revolve(Revolve {
                sketch_id: id(2),
                mode: ExtrudeMode::NewBody,
                owns_faces: true,
                axis: Some(Axis::world(WorldAxis::Y)),
                ..Revolve::default()
            })
        } else {
            Feature::Extrude(Extrude {
                sketch_id: id(2),
                extent: ExtrudeExtent::Blind { depth: -2. },
                picked_mode: Some(ExtrudeMode::NewBody),
                owns_faces: true,
                ..Extrude::default()
            })
        };
        later.manual(
            &part,
            Tx::Create(Create {
                id: id(4),
                operation,
                part_number: Some(2),
                name: "Separate".into(),
                folder: None,
                before: None,
                joins_touching: true,
            }),
        );
        later.manual(
            &part,
            Tx::Edit {
                step_id: id(4),
                change,
            },
        );
        for pending in [false, true] {
            if pending {
                later.project.undo();
            }
            let len = later.project.log_len();
            results.push((later.undo_batch(key), later.project.log_len() == len));
        }
    }
    assert_eq!(results, vec![(Err(Error::Stale), true); 6]);
}

#[derive(Clone, Copy)]
enum Formula {
    Sketch,
    Parameter,
    Gain,
}

fn formula_after_batch(kind: Formula) {
    let (mut f, doc, data) = fixture();
    let offset = Parameter::new("offset", "22 mm");
    let position = match kind {
        Formula::Gain => Parameter::new("gain", "0"),
        _ => Parameter::new("position", "22 mm"),
    };
    let pitch = Parameter::new("pitch", "3 mm");
    f.part_change(data, Tx::SetParameter(pitch.clone()));
    f.part_change(data, Tx::SetParameter(offset.clone()));
    f.part_change(data, Tx::SetParameter(position.clone()));
    f.step(data, 3, original());
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let x = match kind {
        Formula::Sketch => json!(22),
        Formula::Parameter => json!("position"),
        Formula::Gain => json!("22 mm + (offset - 22 mm) * gain"),
    };
    let circle = json!([{"op":"sketch_edit","document":doc,"edit":{
        "action":"round_profile","sketch":id(1),"x_mm":x,"y_mm":2,"radius_mm":1}}]);
    let created = w.batch(doc, &circle, false, Uuid::new_v4()).unwrap();
    let x =
        serde_json::from_value(created["result"]["operations"][0]["x_constraint"].clone()).unwrap();
    let mut resize = json!([{"op":"part_edit","document":doc,"edit":{
        "action":"edit_parameter","parameter":offset.id,"expression":"17 mm"}}]);
    w.batch(doc, &resize, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    resize[0]["edit"]["parameter"] = json!(pitch.id);
    w.batch(doc, &resize, false, Uuid::new_v4()).unwrap();
    let unrelated = w.project.log().last().unwrap().key();

    let formula = |enable| {
        let text = match (kind, enable) {
            (Formula::Gain, true) => "1",
            (Formula::Gain, false) => "0",
            (_, true) => "offset",
            (_, false) => "23 mm",
        };
        let expression = Expression::new(text, Units::default());
        if !matches!(kind, Formula::Sketch) {
            Tx::SetParameter(Parameter {
                expression,
                ..position.clone()
            })
        } else {
            Tx::SetExpression {
                step_id: id(1),
                input: Input::Dimension(x),
                expression: Some(expression),
                settled: None,
            }
        }
    };
    w.manual(
        &w.view().open_data_by_id::<ModelingModule>(data).unwrap(),
        formula(true),
    );
    let now = w.view();
    let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
    let sketch = &part.persistent.build().sketches[0].1;
    let profile = build_profile(id(1), sketch);
    let area = profile
        .regions
        .iter()
        .find(|r| {
            [16., 17.]
                .into_iter()
                .all(|x| r.probe.distance(Point2D::new(x, 2.)) < 1.)
        })
        .unwrap();
    w.manual(
        &part,
        repick(RegionSelection::Regions(vec![
            profile.pick(area, area.probe)
        ])),
    );
    // Check an active pick, a pending pick and then both edits pending.
    let mut results = Vec::new();
    for undone in 0..=2 {
        if undone != 0 {
            w.project.undo();
        }
        let mut other = Window::new(w.project.fork_replica(UserId::new()));
        other.undo_batch(unrelated).unwrap();
        results.push(other.undo_batch(key));
        // A different session can hide the formula without discarding it.
        other.manual(&part, formula(false));
        results.push(other.undo_batch(key));
    }
    assert_eq!(results, vec![Err(Error::Stale); 6]);
    // Replacing both pending edits on their own stack removes the link.
    w.manual(&part, formula(false));
    w.undo_batch(key).unwrap();
}

#[test]
fn a_later_sketch_formula_can_create_a_region_needed_by_redo() {
    formula_after_batch(Formula::Sketch);
}

#[test]
fn a_later_parameter_formula_can_create_a_region_needed_by_redo() {
    formula_after_batch(Formula::Parameter);
}

#[test]
fn a_later_multiplier_can_expose_a_parameter_change_hidden_at_zero() {
    formula_after_batch(Formula::Gain);
}

#[test]
fn whole_sketch_history_still_accepts_text_outside_the_individual_pick_solver() {
    use modeling_module::operation::{
        sketch::SketchEntity,
        sketch_text::{SketchFont, SketchText, TextAlign, TextPlace},
    };
    let (mut f, doc, data) = fixture();
    let mut sketch = super::circles();
    sketch.entities = vec![
        (
            id(41),
            SketchEntity::Line {
                start: id(10),
                end: id(20),
            },
        ),
        (
            id(42),
            SketchEntity::Text(Box::new(SketchText {
                on: id(41),
                content: "I".into(),
                font: SketchFont::default(),
                height: 2.,
                align: TextAlign::Left,
                stands: TextPlace::OnLine,
                mirrored: false,
                turned: false,
            })),
        ),
    ];
    sketch.construction = vec![id(41)];
    f.step(data, 3, Feature::Sketch(sketch));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let mut op = command(doc, "extrude", None);
    op["edit"]["sketch"] = json!(id(3));
    let request = Uuid::new_v4();
    w.batch(doc, &json!([op]), false, request).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(super::revert::committed(&w.project, request));
    w.undo_batch(key).unwrap();
}

pub(super) fn side_holes() -> (super::Sketch, RegionSelection, RegionSelection) {
    use modeling_module::operation::sketch::{
        Plane, Sketch, SketchEntity, SketchPlane, SketchPoint,
    };
    let mut sketch = Sketch {
        plane: SketchPlane::World(Plane::YZ),
        ..Sketch::default()
    };
    for (n, z) in [(10, 0.25), (20, 0.75)] {
        sketch.points.push((
            id(n),
            SketchPoint {
                pos: Point2D::new(0.5, z),
                fixed: true,
            },
        ));
        sketch.entities.push((
            id(n + 1),
            SketchEntity::Circle {
                center: id(n),
                radius: 0.1,
            },
        ));
    }
    let profile = build_profile(id(3), &sketch);
    let regions = |below| {
        let picks = profile
            .regions
            .iter()
            .filter(|r| r.probe.y < below)
            .map(|r| profile.pick(r, r.probe))
            .collect();
        RegionSelection::Regions(sketch.region_picks(id(3), picks))
    };
    let one = regions(0.5);
    let both = regions(1.);
    assert_ne!(one, both);
    (sketch, one, both)
}

fn pending_stock(turn: bool, mode: ExtrudeMode) {
    use modeling_module::number::Number;
    let mut f = super::Fixture::new();
    let (doc, data) = f.part(0.);
    let (sketch, one, both) = side_holes();
    let (raise, operation, change) = if turn {
        let height = Parameter::new("height", "0.5 mm");
        f.part_change(data, Tx::SetParameter(height.clone()));
        f.part_change(
            data,
            Tx::SetExpression {
                step_id: id(2),
                input: Input::Number(Number::Depth),
                expression: Some(Expression::new("height", Units::default())),
                settled: None,
            },
        );
        (
            json!({"action":"edit_parameter","parameter":height.id,"expression":"1 mm"}),
            Feature::Revolve(Revolve {
                sketch_id: id(3),
                axis: Some(Axis::world(WorldAxis::Z)),
                angle: std::f64::consts::TAU,
                mode,
                regions: one,
                ..Revolve::default()
            }),
            ModelingChange::Revolve(RevolveChange::SetRegions(both)),
        )
    } else {
        f.part_change(
            data,
            Tx::Edit {
                step_id: id(2),
                change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
                    depth: 0.5,
                })),
            },
        );
        (
            json!({"action":"number","step":id(2),"field":"depth","value":1.,"unit":"mm"}),
            Feature::Extrude(Extrude {
                sketch_id: id(3),
                picked_mode: Some(mode),
                owns_faces: mode == ExtrudeMode::NewBody,
                regions: one,
                ..Extrude::default()
            }),
            ModelingChange::Extrude(ExtrudeChange::SetRegions(both)),
        )
    };
    f.step(data, 3, Feature::Sketch(sketch));
    f.step(data, 4, operation);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"part_edit","document":doc.uuid(),"edit":raise}]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.manual(
        &w.view().open_data_by_id::<ModelingModule>(data).unwrap(),
        Tx::Edit {
            step_id: id(4),
            change,
        },
    );
    let now = w.view();
    let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
    design_tools::part_edit::check_profile_result(&now, data, &part.persistent.build(), id(4))
        .unwrap();
    w.project.undo();
    let mut other = Window::new(w.project.fork_replica(UserId::new()));
    let len = other.project.log_len();
    if mode == ExtrudeMode::NewBody {
        other.undo_batch(key).unwrap();
    } else {
        assert_eq!(other.undo_batch(key), Err(Error::Stale));
        assert_eq!(other.project.log_len(), len);
        // Switching the mode on another stack can hide the cutter without
        // clearing its Redo. Undo of that switch will need the stock again.
        let change = if turn {
            ModelingChange::Revolve(RevolveChange::SetMode(ExtrudeMode::NewBody))
        } else {
            ModelingChange::Extrude(ExtrudeChange::SetMode(Some(ExtrudeMode::NewBody)))
        };
        other.manual(
            &part,
            Tx::Edit {
                step_id: id(4),
                change,
            },
        );
        assert_eq!(other.undo_batch(key), Err(Error::Stale));
    }
}

#[test]
fn a_pending_second_hole_needs_the_extra_stock_even_when_the_first_hole_still_cuts() {
    pending_stock(false, ExtrudeMode::Subtract);
    pending_stock(true, ExtrudeMode::Subtract);
    pending_stock(false, ExtrudeMode::NewBody);
}

#[test]
fn a_later_shell_opening_or_hole_end_face_can_start_using_a_selected_solid() {
    use modeling_module::operation::{
        hole::{Hole, HoleChange},
        shell::{Shell, ShellChange},
    };
    let (mut f, doc, data) = fixture();
    f.cube(data, 20., 5);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let selected = picks(&mut w, doc);
    w.batch(
        doc,
        &json!([command(doc, "extrude", Some(&selected))]),
        false,
        Uuid::new_v4(),
    )
    .unwrap();
    let key = w.project.log().last().unwrap().key();
    let now = w.view();
    let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
    let model = part.persistent.build();
    let cap = |z: f64| {
        model
            .shape
            .faces()
            .filter_map(|f| model.names.reference(&Shape::from_face(&f), &model.shape))
            .find(|r| (r.fingerprint.centroid[2] - z).abs() < 1e-6)
            .unwrap()
    };
    let mut results = Vec::new();
    for (operation, change) in [
        (
            Feature::Shell(Shell {
                faces: vec![cap(1.)],
                ..Shell::default()
            }),
            ModelingChange::Shell(ShellChange::SetFaces(vec![cap(4.)])),
        ),
        (
            Feature::Hole(Hole {
                centers: vec![Point2D::new(20.5, 0.5)],
                drill: None,
                ..Hole::new(0.1)
            }),
            ModelingChange::Hole(HoleChange::SetExtent(ExtrudeExtent::UpToFace(Box::new(
                cap(4.),
            )))),
        ),
    ] {
        let mut later = Window::new(w.project.fork_replica(UserId::new()));
        later.manual(
            &part,
            Tx::Create(Create {
                id: id(7),
                operation,
                part_number: None,
                name: "Separate".into(),
                folder: None,
                before: None,
                joins_touching: true,
            }),
        );
        let mut independent = Window::new(later.project.fork_replica(UserId::new()));
        independent.undo_batch(key).unwrap();
        later.manual(
            &part,
            Tx::Edit {
                step_id: id(7),
                change,
            },
        );
        // The target may be active when its edit is undone, or pending too.
        for _ in 0..2 {
            later.project.undo();
            let mut other = Window::new(later.project.fork_replica(UserId::new()));
            results.push(other.undo_batch(key));
        }
    }
    assert_eq!(results, vec![Err(Error::Stale); 4]);
}

#[test]
fn a_selected_add_must_keep_the_body_it_was_joined_to() {
    let (f, doc, _) = fixture();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let mut append = |mode: &str, depth: f64| {
        let issued = picks(&mut w, doc);
        let mut op = command(doc, "extrude", Some(&json!([issued[0]])));
        op["edit"]["mode"] = json!(mode);
        op["edit"]["depth_mm"] = json!(depth);
        w.batch(doc, &json!([op]), false, Uuid::new_v4()).unwrap();
        w.project.log().last().unwrap().key()
    };
    let flange = append("new_body", 4.);
    let seat = append("add", 8.);
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(flange), Err(Error::Stale));
    assert_eq!(w.project.log_len(), len);
    w.undo_batch(seat).unwrap();
}

// One 0.2 mm circle over each block at the given sketch height.
fn top_holes(z: f64, centers: &[f64]) -> (super::Sketch, RegionSelection) {
    use modeling_module::operation::sketch::{
        Plane, Sketch, SketchEntity, SketchPlane, SketchPoint,
    };
    let mut sketch = Sketch {
        plane: SketchPlane::World(Plane::XY).with_offset(z),
        ..Sketch::default()
    };
    for (&x, n) in centers.iter().zip((20..).step_by(2)) {
        sketch.points.push((
            id(n),
            SketchPoint {
                pos: Point2D::new(x, 0.5),
                fixed: true,
            },
        ));
        sketch.entities.push((
            id(n + 1),
            SketchEntity::Circle {
                center: id(n),
                radius: 0.1,
            },
        ));
    }
    let profile = build_profile(id(5), &sketch);
    assert_eq!(profile.regions.len(), centers.len());
    let picks = profile
        .regions
        .iter()
        .map(|r| profile.pick(r, r.probe))
        .collect();
    let regions = RegionSelection::Regions(sketch.region_picks(id(5), picks));
    (sketch, regions)
}

enum Shorten {
    Depth,
    Formula,
    Parameter,
    Offset,
    Datum,
    ClearFaces,
}

fn short_cut_fixture(edit: Shorten) -> (super::Fixture, Uuid, project::DataId, Tx) {
    use modeling_module::number::Number;
    let mut f = super::Fixture::new();
    let (doc, data) = f.part(0.);
    let depth =
        |depth| ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind { depth }));
    f.part_change(
        data,
        Tx::Edit {
            step_id: id(2),
            change: depth(0.5),
        },
    );
    f.cube(data, 2., 3);
    let (mut sketch, regions) = top_holes(1.5, &[0.5, 2.5]);
    if matches!(edit, Shorten::Datum) {
        use modeling_module::operation::{datum::DatumPlane, sketch::SketchPlane};
        f.step(
            data,
            7,
            Feature::Datum(DatumPlane {
                offset: 1.5,
                ..DatumPlane::default()
            }),
        );
        sketch.plane = SketchPlane::Datum(id(7));
    }
    f.step(data, 5, Feature::Sketch(sketch));
    let mut cut = Extrude {
        sketch_id: id(5),
        picked_mode: Some(ExtrudeMode::Subtract),
        extent: ExtrudeExtent::Blind { depth: -1.25 },
        regions,
        ..Extrude::default()
    };
    let tx = match edit {
        Shorten::Depth => Tx::Edit {
            step_id: id(6),
            change: depth(-0.75),
        },
        Shorten::Formula => Tx::SetExpression {
            step_id: id(6),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("-0.75 mm", Units::default())),
            settled: None,
        },
        Shorten::Parameter => {
            let travel = Parameter::new("travel", "-1.25 mm");
            f.part_change(data, Tx::SetParameter(travel.clone()));
            f.part_change(data, Tx::SetParameter(Parameter::new("feed", "travel")));
            Tx::SetParameter(Parameter {
                expression: Expression::new("-0.75 mm", Units::default()),
                ..travel
            })
        }
        Shorten::Offset => Tx::Edit {
            step_id: id(5),
            change: ModelingChange::Sketch(
                modeling_module::operation::sketch::SketchChange::SetOffset(2.),
            ),
        },
        Shorten::Datum => Tx::Edit {
            step_id: id(7),
            change: ModelingChange::Datum(
                modeling_module::operation::datum::DatumChange::SetOffset(2.),
            ),
        },
        Shorten::ClearFaces => {
            let model = f
                .view()
                .open_data_by_id::<ModelingModule>(data)
                .unwrap()
                .persistent
                .build();
            let cap = model
                .shape
                .faces()
                .filter_map(|face| {
                    model
                        .names
                        .reference(&Shape::from_face(&face), &model.shape)
                })
                .find(|r| (r.fingerprint.centroid[2] - 1.).abs() < 1e-6)
                .unwrap();
            cut.faces.push(cap);
            cut.extent = ExtrudeExtent::Blind { depth: -0.75 };
            Tx::Edit {
                step_id: id(6),
                change: ModelingChange::Extrude(ExtrudeChange::SetFaces(vec![])),
            }
        }
    };
    f.step(data, 6, Feature::Extrude(cut));
    if matches!(edit, Shorten::Parameter) {
        f.part_change(
            data,
            Tx::SetExpression {
                step_id: id(6),
                input: Input::Number(Number::Depth),
                expression: Some(Expression::new("feed", Units::default())),
                settled: None,
            },
        );
    }
    (f, doc.uuid(), data, tx)
}

fn raised_stock(edit: Shorten) -> (Window, project::DataId, project::LogKey, Tx) {
    let (f, doc, data, tx) = short_cut_fixture(edit);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let raise = json!([{"op":"part_edit","document":doc,"edit":{
        "action":"number","step":id(2),"field":"depth","value":1.,"unit":"mm"}}]);
    w.batch(doc, &raise, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    (w, data, key, tx)
}

fn pending_shorter_cut(edit: Shorten) {
    let (mut w, data, key, tx) = raised_stock(edit);
    let view = w.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let mut independent = Window::new(w.project.fork_replica(UserId::new()));
    independent.manual(
        &part,
        Tx::Rename(super::Rename {
            id: id(6),
            new_name: "Paired cut".into(),
        }),
    );
    independent.undo_batch(key).unwrap();
    w.manual(&part, tx);
    let now = w.view();
    let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
    design_tools::part_edit::check_profile_result(&now, data, &part.persistent.build(), id(6))
        .unwrap();
    w.project.undo();
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    assert_eq!(w.project.log_len(), len);
    w.project.redo();
    let now = w.view();
    let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
    design_tools::part_edit::check_profile_result(&now, data, &part.persistent.build(), id(6))
        .unwrap();
}

#[test]
fn a_pending_shorter_cut_needs_stock_under_both_regions() {
    pending_shorter_cut(Shorten::Depth);
}

#[test]
fn a_pending_depth_formula_needs_stock_under_both_regions() {
    pending_shorter_cut(Shorten::Formula);
}

#[test]
fn a_pending_parameter_can_shorten_a_cut_through_an_existing_formula() {
    pending_shorter_cut(Shorten::Parameter);
}

#[test]
fn shifting_the_profile_plane_can_leave_one_hole_above_the_stock() {
    pending_shorter_cut(Shorten::Offset);
}

#[test]
fn moving_the_datum_behind_a_profile_can_leave_one_hole_above_the_stock() {
    pending_shorter_cut(Shorten::Datum);
}

fn hidden_cut(edit: Shorten) {
    let (mut w, data, key, tx) = raised_stock(edit);
    let initial = w.view();
    let part = initial.open_data_by_id::<ModelingModule>(data).unwrap();
    let clearing = matches!(
        tx,
        Tx::Edit {
            change: ModelingChange::Extrude(ExtrudeChange::SetFaces(_)),
            ..
        }
    );
    w.manual(&part, tx);
    w.project.undo();
    let mut other = Window::new(w.project.fork_replica(UserId::new()));
    let changes = if clearing {
        vec![
            ExtrudeChange::SetRegions(RegionSelection::All),
            ExtrudeChange::SetMode(Some(ExtrudeMode::NewBody)),
        ]
    } else {
        // Select the unchanged block's top, before either hole is cut.
        let mut stock = part.persistent.clone();
        stock.apply(Tx::Suppress {
            step_id: id(6),
            suppressed: true,
        });
        let model = stock.build();
        let cap = model
            .shape
            .faces()
            .filter_map(|face| {
                model
                    .names
                    .reference(&Shape::from_face(&face), &model.shape)
            })
            .find(|r| r.name.step == id(4) && (r.fingerprint.centroid[2] - 1.).abs() < 1e-6)
            .unwrap();
        vec![ExtrudeChange::SetFaces(vec![cap])]
    };
    for change in &changes {
        other.manual(
            &part,
            Tx::Edit {
                step_id: id(6),
                change: ModelingChange::Extrude(change.clone()),
            },
        );
    }
    let len = other.project.log_len();
    assert_eq!(other.undo_batch(key), Err(Error::Stale));
    assert_eq!(other.project.log_len(), len);
    for _ in changes {
        other.project.undo();
    }
    w.project.receive(other.project.log(), &modules::registry());
    w.project.redo();
    let now = w.view();
    let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
    design_tools::part_edit::check_profile_result(&now, data, &part.persistent.build(), id(6))
        .unwrap();
}

#[test]
fn a_face_switch_on_another_stack_can_hide_a_pending_depth_edit() {
    hidden_cut(Shorten::Depth);
}

#[test]
fn a_mode_and_region_switch_can_hide_a_pending_return_to_the_sketch() {
    hidden_cut(Shorten::ClearFaces);
}

#[test]
fn clearing_faces_can_restore_a_two_region_cut_on_redo() {
    pending_shorter_cut(Shorten::ClearFaces);
}

#[test]
fn new_body_can_still_use_stock_to_resolve_its_extent() {
    for (extent, z) in [
        (ExtrudeExtent::ThroughAll, -1.),
        (ExtrudeExtent::UpToNext, -1.),
        (ExtrudeExtent::UpToNextBackward, 2.),
    ] {
        let mut f = super::Fixture::new();
        let (doc, data) = f.part(0.);
        // Only the square sketch remains. Create its block through the grant.
        f.part_change(
            data,
            Tx::Delete(modeling_module::persistent_data::Delete {
                id: id(2),
                name: "Step 2".into(),
            }),
        );
        let (sketch, regions) = top_holes(z, &[0.5]);
        f.step(data, 5, Feature::Sketch(sketch));
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let mut op = command(doc.uuid(), "extrude", None);
        op["edit"]["depth_mm"] = json!(1.);
        w.batch(doc.uuid(), &json!([op]), false, Uuid::new_v4())
            .unwrap();
        let key = w.project.log().last().unwrap().key();
        let view = w.view();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        w.manual(
            &part,
            Tx::Create(Create {
                id: id(6),
                operation: Feature::Extrude(Extrude {
                    sketch_id: id(5),
                    picked_mode: Some(ExtrudeMode::NewBody),
                    owns_faces: true,
                    regions,
                    extent,
                    ..Extrude::default()
                }),
                part_number: Some(2),
                name: "Insert".into(),
                folder: None,
                before: None,
                joins_touching: true,
            }),
        );
        let check = |w: &Window| {
            let built = w
                .view()
                .open_data_by_id::<ModelingModule>(data)
                .unwrap()
                .persistent
                .build();
            assert!(built.errors.is_empty(), "{:?}", built.errors);
            assert_eq!(built.body_count(), 2);
        };
        check(&w);
        w.project.undo();
        let len = w.project.log_len();
        assert_eq!(w.undo_batch(key), Err(Error::Stale));
        assert_eq!(w.project.log_len(), len);
        w.project.redo();
        check(&w);
    }
}

#[test]
fn a_new_cut_needs_the_formula_on_the_datum_behind_its_sketch() {
    use modeling_module::{
        number::Number,
        operation::{datum::DatumPlane, sketch::SketchPlane},
    };
    let mut f = super::Fixture::new();
    let (doc, data) = f.part(0.);
    f.part_change(
        data,
        Tx::Edit {
            step_id: id(2),
            change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
                depth: 0.5,
            })),
        },
    );
    f.cube(data, 2., 3);
    let offset = Parameter::new("height", "2 mm");
    let spare = Parameter::new("unused", "2 mm");
    for p in [&offset, &spare] {
        f.part_change(data, Tx::SetParameter(p.clone()));
    }
    f.step(
        data,
        7,
        Feature::Datum(DatumPlane {
            offset: 2.,
            ..DatumPlane::default()
        }),
    );
    f.part_change(
        data,
        Tx::SetExpression {
            step_id: id(7),
            input: Input::Number(Number::Offset),
            expression: Some(Expression::new("height", Units::default())),
            settled: None,
        },
    );
    let (mut sketch, regions) = top_holes(1.5, &[0.5, 2.5]);
    sketch.plane = SketchPlane::Datum(id(7));
    f.step(data, 5, Feature::Sketch(sketch));
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let mut lower = |p: Parameter| {
        let ops = json!([{"op":"part_edit","document":doc.uuid(),"edit":{
            "action":"edit_parameter","parameter":p.id,"expression":"1.5 mm"}}]);
        w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
        w.project.log().last().unwrap().key()
    };
    let change = lower(offset);
    let unrelated = lower(spare);
    w.manual(
        &w.view().open_data_by_id::<ModelingModule>(data).unwrap(),
        Tx::Create(Create {
            id: id(6),
            name: "Paired cut".into(),
            before: None,
            operation: Feature::Extrude(Extrude {
                sketch_id: id(5),
                picked_mode: Some(ExtrudeMode::Subtract),
                extent: ExtrudeExtent::Blind { depth: -1.25 },
                regions,
                ..Extrude::default()
            }),
            part_number: None,
            joins_touching: false,
            folder: None,
        }),
    );
    let now = w.view();
    let part = now.open_data_by_id::<ModelingModule>(data).unwrap();
    design_tools::part_edit::check_profile_result(&now, data, &part.persistent.build(), id(6))
        .unwrap();
    w.project.undo();
    // At 2 mm the bottom of the cutter is above the first block but still
    // inside the second. Restoring the datum must not cost us a hole on Redo.
    let mut other = Window::new(w.project.fork_replica(UserId::new()));
    let len = other.project.log_len();
    assert_eq!(other.undo_batch(change), Err(Error::Stale));
    assert_eq!(other.project.log_len(), len);
    other.undo_batch(unrelated).unwrap();
}

//! The merge table of the foundations plan ("History, branches and merge"): what two writers
//! who had not seen each other's edits get once their entries meet, on a real part. Every row
//! checks that both peers derive the same result, the same review items and the same repairs
//! (`docs/specs/history-semantics.md` sections 6 and 16). The row of the material library
//! comes with the materials.

#[path = "common/peers.rs"]
mod peers;

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::FilletChange;
use modeling_module::operation::sketch::{
    projected_point_ids, Point2D, Sketch, SketchChange, SketchConstraint, SketchPoint, ORIGIN,
};
use modeling_module::operation::sketch_fillet::CornerSize;
use modeling_module::operation::sketch_pattern::{AngleSpread, PatternKind, SketchPattern};
use modeling_module::operation::sketch_polygon::{
    polygon_part, PolygonFit, PolygonPart, SketchPolygon,
};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{ModelingTransaction, Rename};
use modeling_module::session_data::Rollback;
use peers::{
    assert_alike, bracket, bracket_of, corner_of, create, depth, depth_of, line, new_part,
    plain_rectangle, point, rectangle, sketch_both_ways, sketch_edit, sync, take_control, Draws,
    FILLET, POLYGON, PROJECTED, SKETCH,
};
use project::{BranchId, ChangeBuilder, LostEdit, Path, ViewReport};
use serde_json::json;
use uuid::Uuid;

#[test]
fn depths_set_apart_keep_the_higher_key_and_open_one_item_alike_on_both_peers() {
    let reg = modules::registry();
    for alex_higher in [false, true] {
        let mut alex = bracket(&reg);
        let mut robin = alex.fork(2);
        if alex_higher {
            alex.get_ahead_of(&robin, &reg);
        } else {
            robin.get_ahead_of(&alex, &reg);
        }
        let eight = alex.commit(&reg, depth(8.0));
        let twelve = robin.commit(&reg, depth(12.0));
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let higher = if eight > twelve { 8.0 } else { 12.0 };
        assert_eq!(depth_of(&alex, &reg), higher);
        let items = alex.items(&reg);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].data, alex.part);
        assert_eq!(items[0].keys, {
            let mut keys = vec![eight, twelve];
            keys.sort();
            keys
        });
        assert!(alex.lost(&reg).is_empty());
    }
}

#[test]
fn a_depth_set_after_seeing_the_other_wins_in_every_delivery_order_without_an_item() {
    let reg = modules::registry();
    let mut alex = bracket(&reg);
    let mut robin = alex.fork(2);
    let mut sam = alex.fork(3);
    alex.commit(&reg, depth(8.0));
    robin.receive(&alex, &reg);
    robin.commit(&reg, depth(12.0));
    sam.receive(&robin, &reg);
    sam.receive(&alex, &reg);
    alex.receive(&robin, &reg);

    for peer in [&alex, &robin, &sam] {
        assert_eq!(depth_of(peer, &reg), 12.0);
        assert!(peer.items(&reg).is_empty());
        assert!(peer.lost(&reg).is_empty());
    }
    assert_alike(&alex, &sam, &reg);
}

#[test]
fn an_older_offline_edit_arriving_after_a_merge_leaves_the_merged_result() {
    let reg = modules::registry();
    let mut alex = bracket(&reg);
    let mut robin = alex.fork(2);
    let tall = BranchId::new();
    robin.project.create_branch(tall, "Tall", &reg).unwrap();
    robin.commit(&reg, depth(20.0));
    alex.receive(&robin, &reg);
    let offline = robin.commit(&reg, depth(30.0));
    alex.get_ahead_of(&robin, &reg);
    let heads = alex.project.heads();
    alex.project
        .merge_branch_at(tall, BranchId::main(), heads)
        .unwrap();
    assert_eq!(depth_of(&alex, &reg), 20.0);
    let merge = alex.last();
    assert!(offline < merge, "the offline edit has the lower clock");

    alex.receive(&robin, &reg);
    assert_eq!(depth_of(&alex, &reg), 20.0, "the merge keeps what it took");
    alex.project.switch_branch(tall);
    assert_eq!(depth_of(&alex, &reg), 30.0, "Tall shows the late edit");
    alex.project.switch_branch(BranchId::main());
    assert!(alex.items(&reg).is_empty());
    assert!(alex.lost(&reg).is_empty());
}

#[test]
fn an_edit_of_a_step_the_other_side_deleted_has_no_effect_in_either_key_order() {
    let reg = modules::registry();
    for edit_higher in [false, true] {
        let mut alex = bracket(&reg);
        let mut robin = alex.fork(2);
        if edit_higher {
            alex.get_ahead_of(&robin, &reg);
        } else {
            robin.get_ahead_of(&alex, &reg);
        }
        let edit = alex.commit(
            &reg,
            ModelingTransaction::Edit {
                step_id: FILLET,
                change: ModelingChange::Fillet(FilletChange::SetRadius(3.0)),
            },
        );
        let delete = robin.commit(
            &reg,
            ModelingTransaction::Delete(modeling_module::persistent_data::Delete {
                id: FILLET,
                name: "Fillet 2".into(),
            }),
        );
        assert_eq!(edit > delete, edit_higher);
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert!(alex.data(&reg).steps().iter().all(|s| s.id != FILLET));
        assert_eq!(
            alex.lost(&reg),
            [LostEdit {
                branch: BranchId::main(),
                data: alex.part,
                entry: edit,
                object: json!({ "step": FILLET }),
                removed_by: (!edit_higher).then_some(delete),
                undone: None,
            }]
        );
    }
}

#[test]
fn a_step_deleted_after_seeing_an_edit_of_it_loses_nothing() {
    let reg = modules::registry();
    let mut alex = bracket(&reg);
    let mut robin = alex.fork(2);
    alex.commit(
        &reg,
        ModelingTransaction::Edit {
            step_id: FILLET,
            change: ModelingChange::Fillet(FilletChange::SetRadius(3.0)),
        },
    );
    robin.receive(&alex, &reg);
    robin.commit(
        &reg,
        ModelingTransaction::Delete(modeling_module::persistent_data::Delete {
            id: FILLET,
            name: "Fillet 2".into(),
        }),
    );
    alex.receive(&robin, &reg);

    assert_alike(&alex, &robin, &reg);
    assert!(alex.data(&reg).steps().iter().all(|s| s.id != FILLET));
    assert!(alex.lost(&reg).is_empty());
}

#[test]
fn a_constraint_on_a_projected_point_the_other_side_deleted_has_no_effect_in_either_key_order() {
    let reg = modules::registry();
    let projected = projected_point_ids(PROJECTED)[0];
    for constraint_higher in [false, true] {
        let mut alex = bracket(&reg);
        let mut robin = alex.fork(2);
        if constraint_higher {
            alex.get_ahead_of(&robin, &reg);
        } else {
            robin.get_ahead_of(&alex, &reg);
        }
        let constraint = Uuid::from_u128(130);
        let add = alex.commit(
            &reg,
            sketch_edit(SketchChange::AddConstraint {
                id: constraint,
                constraint: SketchConstraint::Coincident {
                    a: projected,
                    b: point(2),
                },
            }),
        );
        let delete = robin.commit(
            &reg,
            sketch_edit(SketchChange::DeleteEntity { id: PROJECTED }),
        );
        assert_eq!(add > delete, constraint_higher);
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let sketch = alex.sketch(&reg);
        assert!(sketch.entities.iter().all(|(id, _)| *id != PROJECTED));
        assert!(sketch.constraints.iter().all(|(id, _)| *id != constraint));
        let solved = solve_sketch(&sketch, None);
        assert!(
            solved
                .positions
                .iter()
                .any(|(id, p)| *id == point(2) && *p == Point2D::new(40.0, 25.0)),
            "the stored constraint is skipped and moves nothing: {:?}",
            solved.positions
        );
        assert_eq!(
            alex.lost(&reg),
            [LostEdit {
                branch: BranchId::main(),
                data: alex.part,
                entry: add,
                object: json!({ "step": SKETCH, "sketch": projected }),
                removed_by: (!constraint_higher).then_some(delete),
                undone: None,
            }]
        );
    }
}

#[test]
fn constraints_added_apart_to_one_sketch_both_stay() {
    let reg = modules::registry();
    let mut alex = bracket(&reg);
    let mut robin = alex.fork(2);
    let (horizontal, vertical) = (Uuid::from_u128(131), Uuid::from_u128(132));
    alex.commit(
        &reg,
        sketch_edit(SketchChange::AddConstraint {
            id: horizontal,
            constraint: SketchConstraint::Horizontal { line: line(0) },
        }),
    );
    robin.commit(
        &reg,
        sketch_edit(SketchChange::AddConstraint {
            id: vertical,
            constraint: SketchConstraint::Vertical { line: line(1) },
        }),
    );
    sync(&mut [&mut alex, &mut robin], &reg);

    assert_alike(&alex, &robin, &reg);
    let ids: Vec<Uuid> = alex
        .sketch(&reg)
        .constraints
        .iter()
        .map(|(id, _)| *id)
        .collect();
    assert!(ids.contains(&horizontal) && ids.contains(&vertical));
    assert!(alex.items(&reg).is_empty());
    assert!(alex.lost(&reg).is_empty());
}

#[test]
fn documents_made_apart_with_one_name_both_stay_with_a_number_on_the_higher_key() {
    let reg = modules::registry();
    let mut alex = bracket(&reg);
    let mut robin = alex.fork(2);
    let (plate_a, key_a) = new_part(&mut alex, &reg, "/Plate");
    let (plate_b, key_b) = new_part(&mut robin, &reg, "/Plate");
    sync(&mut [&mut alex, &mut robin], &reg);

    assert_alike(&alex, &robin, &reg);
    let ((lower, _), (higher, higher_key)) = if key_a < key_b {
        ((plate_a, key_a), (plate_b, key_b))
    } else {
        ((plate_b, key_b), (plate_a, key_a))
    };
    for peer in [&alex, &robin] {
        assert_eq!(
            peer.path_of(&reg, lower),
            Some(Path::new("/Plate".into()).unwrap())
        );
        assert_eq!(
            peer.path_of(&reg, higher),
            Some(Path::new("/Plate (2)".into()).unwrap())
        );
    }
    assert_eq!(
        alex.reports(&reg),
        [ViewReport::NameTaken {
            entry: higher_key,
            document: higher,
            asked: Path::new("/Plate".into()).unwrap(),
        }]
    );
}

#[test]
fn two_renames_of_one_parameter_keep_the_lower_key() {
    let reg = modules::registry();
    for width_higher in [false, true] {
        let mut alex = bracket(&reg);
        let mut robin = alex.fork(2);
        if width_higher {
            alex.get_ahead_of(&robin, &reg);
        } else {
            robin.get_ahead_of(&alex, &reg);
        }
        let width = alex.commit(
            &reg,
            ModelingTransaction::RenameParameter {
                from: "w".into(),
                to: "width".into(),
            },
        );
        let wide = robin.commit(
            &reg,
            ModelingTransaction::RenameParameter {
                from: "w".into(),
                to: "wide".into(),
            },
        );
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        let (kept, lost) = if width < wide {
            ("width", wide)
        } else {
            ("wide", width)
        };
        let names: Vec<String> = alex
            .data(&reg)
            .parameters()
            .iter()
            .map(|p| p.name.clone())
            .filter(|n| !n.starts_with("pad_"))
            .collect();
        assert_eq!(names, [kept]);
        assert_eq!(
            alex.lost(&reg),
            [LostEdit {
                branch: BranchId::main(),
                data: alex.part,
                entry: lost,
                object: json!({ "parameter": "w" }),
                removed_by: None,
                undone: None,
            }]
        );
    }
}

#[test]
fn a_document_made_in_a_folder_the_other_side_deleted_shows_in_its_parent() {
    let reg = modules::registry();
    for create_higher in [false, true] {
        let mut alex = bracket(&reg);
        let view = alex.project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        view.create_folder(&mut cb, Path::new("/Parts".into()).unwrap())
            .unwrap();
        alex.project.apply_changes(cb, &reg).unwrap();
        let mut robin = alex.fork(2);
        if create_higher {
            alex.get_ahead_of(&robin, &reg);
        } else {
            robin.get_ahead_of(&alex, &reg);
        }
        let (pin, created) = new_part(&mut alex, &reg, "/Parts/Pin");
        let view = robin.project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        view.delete_folder(&mut cb, &Path::new("/Parts".into()).unwrap());
        robin.project.apply_changes(cb, &reg).unwrap();
        let deleted = robin.last();
        assert_eq!(created > deleted, create_higher);
        sync(&mut [&mut alex, &mut robin], &reg);

        assert_alike(&alex, &robin, &reg);
        assert_eq!(
            alex.path_of(&reg, pin),
            Some(Path::new("/Pin".into()).unwrap())
        );
        assert!(alex.project.create_view(&reg).unwrap().folders().is_empty());
        assert_eq!(
            alex.reports(&reg),
            [ViewReport::FolderDeleted {
                entry: if create_higher { created } else { deleted },
                document: pin,
                folder: Path::new("/Parts".into()).unwrap(),
            }]
        );
    }
}

#[test]
fn edits_on_a_step_the_other_side_undid_have_no_effect_until_it_is_redone() {
    let reg = modules::registry();
    let mut alex = bracket(&reg);
    let mut robin = alex.fork(2);
    let base = Uuid::from_u128(4);
    let sketched = alex.commit(&reg, create(base, "Sketch 2", rectangle()));
    robin.receive(&alex, &reg);
    let renamed = robin.commit(
        &reg,
        ModelingTransaction::Rename(Rename {
            id: base,
            new_name: "Base".into(),
        }),
    );
    let on_it = Uuid::from_u128(5);
    robin.commit(
        &reg,
        create(
            on_it,
            "Extrude 2",
            ModelingOperation::Extrude(Extrude {
                sketch_id: base,
                extent: ExtrudeExtent::Blind { depth: 5.0 },
                picked_mode: Some(ExtrudeMode::Add),
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                owns_faces: false,
                taper: 0.0,
            }),
        ),
    );
    alex.project.undo_in(alex.part);
    sync(&mut [&mut alex, &mut robin], &reg);

    assert_alike(&alex, &robin, &reg);
    let steps: Vec<Uuid> = alex.data(&reg).steps().iter().map(|s| s.id).collect();
    assert!(!steps.contains(&base), "Alex undid the sketch");
    assert!(steps.contains(&on_it), "the step Robin added on it stays");
    let view = alex.project.create_view(&reg).unwrap();
    let built = alex.data(&reg).build_until_with(Rollback::End, &view);
    assert!(
        built.errors.iter().any(|e| e.step == on_it),
        "and shows a step error: {:?}",
        built.errors
    );
    assert_eq!(
        alex.lost(&reg),
        [LostEdit {
            branch: BranchId::main(),
            data: alex.part,
            entry: renamed,
            object: json!({ "step": base }),
            removed_by: None,
            undone: Some(sketched),
        }]
    );

    alex.project.redo_in(alex.part);
    sync(&mut [&mut alex, &mut robin], &reg);
    assert_alike(&alex, &robin, &reg);
    let data = alex.data(&reg);
    let sketch = data.steps().iter().find(|s| s.id == base).unwrap();
    assert_eq!(sketch.name, "Base", "the rename takes effect again");
    assert!(alex.lost(&reg).is_empty());
}

fn apply(sketch: &mut Sketch, changes: Vec<SketchChange>) {
    for change in changes {
        sketch.apply_change(change);
    }
}

/// Taking control of the polygon of `sketch` and then what `then` does.
fn control_then(
    sketch: &Sketch,
    then: impl FnOnce(&Sketch) -> Vec<SketchChange>,
) -> Vec<SketchChange> {
    let mut changes = take_control(sketch);
    let mut plain = sketch.clone();
    apply(&mut plain, changes.clone());
    changes.extend(then(&plain));
    changes
}

#[test]
fn a_polygon_drawn_on_after_taking_control_of_it_keeps_that_whoever_edits_the_polygon() {
    let center = polygon_part(POLYGON, PolygonPart::Center);
    let corner = |k| polygon_part(POLYGON, PolygonPart::Corner(k));
    let side = |k| polygon_part(POLYGON, PolygonPart::Side(k));
    let shape = |sides, fit| SketchChange::SetPolygon {
        id: POLYGON,
        polygon: SketchPolygon { center, sides, fit },
    };
    let make = |_: &Sketch| {
        let points = [(center, 200.0), (corner(0), 230.0)];
        let points = points.map(|(id, x)| SketchChange::AddPoint {
            id,
            point: SketchPoint {
                pos: Point2D::new(x, 0.0),
                fixed: false,
            },
        });
        let shape = shape(6, PolygonFit::Inscribed);
        points.into_iter().chain([shape]).collect::<Vec<_>>()
    };
    let moved_by = |sketch: &Sketch, ids: Vec<Uuid>, x: f64| {
        let moves = ids.into_iter().map(|id| {
            let at = sketch.point_position(id).unwrap();
            let pos = Point2D::new(at.x + x, at.y);
            SketchChange::MovePoint { id, pos }
        });
        moves.collect::<Vec<_>>()
    };
    let all = || (0..6).map(corner).chain([center]).collect::<Vec<_>>();
    let circle = polygon_part(POLYGON, PolygonPart::Circle);
    let pattern = SketchChange::SetPattern {
        id: Uuid::from_u128(203),
        pattern: SketchPattern {
            sources: vec![side(2)],
            kind: PatternKind::Circular {
                center: ORIGIN,
                count: 3,
                angle: 1.0,
                spread: AngleSpread::Step,
            },
            mixed_ids: false,
        },
    };
    let slot = |sketch: &Sketch| corner_of(sketch, corner(2), CornerSize::Radius(3.0));
    let then: [(&str, Draws); 9] = [
        ("moves a corner", &|s| moved_by(s, vec![corner(2)], 7.0)),
        ("moves the first corner", &|s| {
            moved_by(s, vec![corner(0)], 7.0)
        }),
        ("moves the center", &|s| moved_by(s, vec![center], 7.0)),
        ("moves all and deletes the center", &|s| {
            let mut changes = moved_by(s, all(), 50.0);
            changes.push(SketchChange::DeletePoint { id: center });
            changes
        }),
        ("sizes the circle", &|_| {
            vec![SketchChange::SetCircleRadius {
                id: circle,
                radius: 4.0,
            }]
        }),
        ("fixes a corner", &|_| {
            vec![SketchChange::SetPointFixed {
                id: corner(2),
                fixed: true,
            }]
        }),
        ("rounds a corner", &slot),
        ("copies a side", &|_| vec![pattern.clone()]),
        ("rounds a corner and moves another", &|s| {
            let mut changes = slot(s);
            changes.extend(moved_by(s, vec![corner(4)], 7.0));
            changes
        }),
    ];
    let edits = [
        vec![shape(8, PolygonFit::Inscribed)],
        vec![shape(4, PolygonFit::Inscribed)],
        vec![shape(6, PolygonFit::Circumscribed)],
        vec![
            shape(8, PolygonFit::Inscribed),
            shape(5, PolygonFit::Inscribed),
        ],
    ];
    let reg = modules::registry();
    let mut wrong = Vec::new();
    for (what, then) in then {
        for (i, edit) in edits.iter().enumerate() {
            let alex = |sketch: &Sketch| control_then(sketch, then);
            let [lower, higher] = sketch_both_ways(make, alex, |_| edit.clone());
            let mut start = bracket_of(&reg, plain_rectangle()).sketch(&reg);
            if lower != higher {
                wrong.push(format!("{what}, edit {i}"));
            }
            if i % 2 == 1 {
                // Some corners went with the sides.
                continue;
            }
            let made = make(&start);
            apply(&mut start, made);
            let (mut control, mut done) = (start.clone(), start.clone());
            apply(&mut control, take_control(&start));
            apply(&mut done, alex(&start));
            let (shown, lost) = lower;
            assert!(lost.is_empty(), "{what}, edit {i}: {lost:?}");
            assert_eq!(shown.fillets, done.fillets, "{what}, edit {i}");
            assert_eq!(shown.patterns, done.patterns, "{what}, edit {i}");
            let moved = |(id, _): &&(Uuid, SketchPoint)| {
                // A copy goes where its source is.
                done.pattern_copy(*id).is_none()
                    && done.point_position(*id) != control.point_position(*id)
            };
            for (id, _) in done.points.iter().filter(moved) {
                let ends = [&shown, &done].map(|sketch| sketch.point_position(*id));
                assert_eq!(ends[0], ends[1], "{what}, edit {i}");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

//! Corrupt a planner's group before the authority sees it. These changes use
//! the right primary data and module, and most use the correct transaction kind.
use super::{AssemblyModule, DrawingModule, ModelingModule, ModelingTransaction as Part};
use assembly_module::{
    assembly::{AssemblyTransaction as A, InstanceChange},
    explosion::ExplosionChange,
};
use desktop_mcp::policy::Operation;
use drawing_module::{DrawingTransaction as D, ViewChange};
use modeling_module::operation::{
    pattern::{Pattern, PatternChange},
    sketch::{Plane, SketchChange, SketchEntity, SketchPlane},
    ModelingChange, ModelingOperation,
};
use modeling_module::persistent_data::Delete;
use project::Change;
use uuid::Uuid;

// Simulate a planner that skipped its unit warning and returned the exact
// requested text. The authority must reject the fit independently.
pub(super) fn ambiguous_override(
    project: &project::Project,
    reg: &project::ModuleRegistry,
    operations: &[Operation],
) -> Option<(project::ProjectView, Uuid, [Change; 1])> {
    use desktop_mcp::policy::assembly_edit::Edit;
    use modeling_module::expression::{Expression, Units};

    let [Operation::AssemblyEdit {
        document,
        output: Some(marker),
        edit:
            Edit::SetOverride {
                instance,
                parameter,
                expression,
            },
    }] = operations
    else {
        return None;
    };
    if marker != "skip_unit_warning" {
        return None;
    }
    let view = project.create_view(reg).unwrap();
    let data = view
        .open_document(project::DocumentId::from_uuid(*document))
        .unwrap()
        .primary();
    let id = instance.id().unwrap();
    let value = Expression::new(expression, Units::default());
    let tx = A::EditInstance {
        id,
        change: InstanceChange::SetOverrides([(*parameter, value)].into()),
    };
    Some((
        view,
        id,
        [Change::new_transaction::<AssemblyModule>(data, tx)],
    ))
}

fn pattern_field(change: &Change) -> Change {
    let (data, original) = change.transaction::<ModelingModule>().unwrap();
    let mut tx = original.clone();
    let Part::Edit {
        change: ModelingChange::Pattern(PatternChange::Set(Pattern::Linear { direction, .. })),
        ..
    } = &mut tx
    else {
        panic!()
    };
    direction.flip = true;
    Change::new_transaction::<ModelingModule>(data, tx)
}

fn wrong_pivot(change: &Change) -> Change {
    let (data, original) = change.transaction::<ModelingModule>().unwrap();
    let mut tx = original.clone();
    let Part::Create(c) = &mut tx else { panic!() };
    let ModelingOperation::Move(movement) = &mut c.operation else {
        panic!()
    };
    assert!(movement.pivot.iter().any(|n| *n != 0.));
    movement.pivot = [0.; 3];
    Change::new_transaction::<ModelingModule>(data, tx)
}

fn override_value(change: &Change) -> Change {
    let (data, original) = change.transaction::<AssemblyModule>().unwrap();
    let mut tx = original.clone();
    let A::EditInstance {
        change: InstanceChange::SetOverrides(values),
        ..
    } = &mut tx
    else {
        panic!()
    };
    values.values_mut().next().unwrap().text = "1".into();
    Change::new_transaction::<AssemblyModule>(data, tx)
}

fn profile(group: &mut [Change]) {
    for change in group {
        let (data, original) = change.transaction::<ModelingModule>().unwrap();
        let mut tx = original.clone();
        let Part::Edit {
            change: ModelingChange::Sketch(edit),
            ..
        } = &mut tx
        else {
            continue;
        };
        match edit {
            SketchChange::SetPolygon { polygon, .. } => polygon.sides += 1,
            SketchChange::AddEntity {
                entity: SketchEntity::Spline { through, .. },
                ..
            } => through.reverse(),
            SketchChange::AddEntity {
                entity: SketchEntity::Arc { start, end, .. },
                ..
            } => std::mem::swap(start, end),
            _ => continue,
        }
        *change = Change::new_transaction::<ModelingModule>(data, tx);
        return;
    }
    panic!("Expected a polygon, slot or spline.");
}

/// The command as it is, and then the item it is about is deleted.
fn deletes_too(op: &Operation, group: &[Change]) -> Change {
    if let Some((data, tx)) = group[0].transaction::<AssemblyModule>() {
        let A::EditJoint { id, .. } = tx else {
            panic!()
        };
        return Change::new_transaction::<AssemblyModule>(data, A::RemoveJoint(*id));
    }
    if let Some((data, tx)) = group[0].transaction::<DrawingModule>() {
        let D::EditNote { id, .. } = tx else { panic!() };
        return Change::new_transaction::<DrawingModule>(data, D::RemoveNote(*id));
    }
    let (data, tx) = group[0].transaction::<ModelingModule>().unwrap();
    let id = match tx {
        Part::Rename(r) => r.id,
        Part::Edit { step_id, .. } => *step_id,
        _ => panic!("{op:?}"),
    };
    let name = String::new();
    Change::new_transaction::<ModelingModule>(data, Part::Delete(Delete { id, name }))
}

pub(super) fn output(op: &Operation) -> Option<&str> {
    match op {
        Operation::SketchEdit { output, .. }
        | Operation::PartEdit { output, .. }
        | Operation::AssemblyEdit { output, .. }
        | Operation::DrawingEdit { output, .. } => output.as_deref(),
        Operation::ChangeExtrude { .. } => None,
    }
}

pub(super) fn alter(op: &Operation, group: &[Change]) -> Option<Vec<Change>> {
    let marker = output(op)?.strip_prefix("tamper_")?;
    let mut changed = group.to_vec();
    match marker {
        "deletes_too" => changed.push(deletes_too(op, group)),
        "pivot" => changed[0] = wrong_pivot(&group[0]),
        "number" => changed[0] = pattern_field(&group[0]),
        "override" => changed[0] = override_value(&group[0]),
        "profile" => profile(&mut changed),
        m if m.starts_with("region_") => {
            changed[0] = super::profiles::regions::alter(m, &group[0]);
        }
        "solver" => {
            let (data, Part::Edit { step_id, .. }) =
                group[0].transaction::<ModelingModule>().unwrap()
            else {
                panic!()
            };
            changed.push(Change::new_transaction::<ModelingModule>(
                data,
                Part::Edit {
                    step_id: *step_id,
                    change: ModelingChange::Sketch(SketchChange::MovePoint {
                        id: Uuid::from_u128(100),
                        pos: modeling_module::operation::sketch::Point2D::new(1., 5.),
                    }),
                },
            ));
        }
        "feature" => {
            let (data, Part::Create(original)) = group[0].transaction::<ModelingModule>().unwrap()
            else {
                panic!()
            };
            let mut c = original.clone();
            match &mut c.operation {
                ModelingOperation::Loft(l) => l.sections.reverse(),
                ModelingOperation::Sweep(s) => s.round.as_mut().unwrap().diameter += 1.,
                ModelingOperation::Combine(b) => b.keep_tools = !b.keep_tools,
                ModelingOperation::Move(m) => m.body.as_mut().unwrap().index += 1,
                ModelingOperation::Scale(s) => s.factor *= 2.,
                ModelingOperation::Fillet(f) => f.radius *= 2.,
                ModelingOperation::Chamfer(c) => c.distance *= 2.,
                ModelingOperation::Shell(s) => s.thickness *= 2.,
                // Still in range, still the same kind. The requested operation
                // must match these individual inputs too.
                ModelingOperation::Pattern(Pattern::Linear { count, .. }) => *count += 1,
                ModelingOperation::Pattern(Pattern::Circular { angle, .. }) => *angle /= 2.,
                ModelingOperation::Pattern(Pattern::Mirror { plane, .. }) => {
                    *plane = SketchPlane::World(Plane::XY);
                }
                _ => panic!(),
            }
            changed[0] = Change::new_transaction::<ModelingModule>(data, Part::Create(c));
        }
        "explosion" => {
            let (data, tx) = group[0].transaction::<AssemblyModule>().unwrap();
            let mut tx = tx.clone();
            match &mut tx {
                A::AddExplosion(e) => e.steps[0].distance += 1.,
                A::EditExplosion {
                    change: ExplosionChange::SetSteps(steps),
                    ..
                } => {
                    // Alter an earlier step while appending the authorized one.
                    steps[0].distance += 1.;
                }
                _ => panic!(),
            }
            changed[0] = Change::new_transaction::<AssemblyModule>(data, tx);
        }
        "sheet" => {
            assert_eq!(changed.len(), 2);
            changed.pop();
        }
        "view" => {
            let (data, D::EditView { id, .. }) = group[0].transaction::<DrawingModule>().unwrap()
            else {
                panic!()
            };
            changed.push(Change::new_transaction::<DrawingModule>(
                data,
                D::EditView {
                    id: *id,
                    change: ViewChange::SetCenters(false),
                },
            ));
        }
        _ => panic!("Unknown test corruption."),
    }
    Some(changed)
}

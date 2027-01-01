//! Corrupt a planner's group before the authority sees it. These changes use
//! the right primary data and module, and most use the correct transaction kind.
use super::{AssemblyModule, DrawingModule, ModelingModule, ModelingTransaction as Part};
use assembly_module::{
    assembly::{AssemblyTransaction as A, InstanceChange},
    explosion::ExplosionChange,
    joint::JointChange,
    motion_link::MotionLinkChange,
    pattern::InstancePatternChange,
};
use desktop_mcp::policy::Operation;
use drawing_module::{DrawingTransaction as D, ViewChange};
use modeling_module::expression::Parameter;
use modeling_module::operation::{
    pattern::{Pattern, PatternChange},
    reference_image::{MovedImage, ReferenceImageChange},
    sketch::{Plane, SketchChange, SketchEntity, SketchPlane},
    ModelingChange, ModelingOperation,
};
use modeling_module::persistent_data::{Delete, Rename};
use project::Change;
use std::{collections::BTreeSet, sync::Mutex};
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
        change: InstanceChange::ChangeOverrides(values),
        ..
    } = &mut tx
    else {
        panic!()
    };
    let value = values.values_mut().next().unwrap();
    value.as_mut().unwrap().text = "1".into();
    Change::new_transaction::<AssemblyModule>(data, tx)
}

/// `change` with `value` for one more parameter than the request names.
fn another_override(change: &Change, value: Option<&str>) -> Change {
    use modeling_module::expression::{Expression, Units};

    let (data, original) = change.transaction::<AssemblyModule>().unwrap();
    let mut tx = original.clone();
    let A::EditInstance {
        change: InstanceChange::ChangeOverrides(values),
        ..
    } = &mut tx
    else {
        panic!()
    };
    let value = value.map(|text| Expression::new(text, Units::default()));
    values.insert(Uuid::from_u128(77), value);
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

/// Changes what the group does to a reference image beyond what its operation says.
fn image(marker: &str, group: &mut Vec<Change>) {
    let (data, Part::Edit { step_id, .. }) = group[0].transaction::<ModelingModule>().unwrap()
    else {
        panic!()
    };
    let edit = |step_id, change| {
        let change = ModelingChange::ReferenceImage(change);
        Change::new_transaction::<ModelingModule>(data, Part::Edit { step_id, change })
    };
    let moved = MovedImage {
        center: [Some(4.), Some(9.)],
        rotation_deg: None,
    };
    let placed = ReferenceImageChange::SetPlacement {
        center: [4., 20.],
        rotation_deg: 0.,
    };
    let step = *step_id;
    match marker {
        "image_opacity" => group.push(edit(step, ReferenceImageChange::SetOpacity(1.))),
        "image_other" => group.push(edit(
            Uuid::from_u128(51),
            ReferenceImageChange::SetWidth(3.),
        )),
        "image_y" => group[0] = edit(step, ReferenceImageChange::MoveNumbers(moved)),
        "image_place" => group[0] = edit(step, placed),
        _ => panic!("{marker}"),
    }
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
        m if m.starts_with("image_") => image(m, &mut changed),
        "pivot" => changed[0] = wrong_pivot(&group[0]),
        "number" => changed[0] = pattern_field(&group[0]),
        "override" => changed[0] = override_value(&group[0]),
        "second_override" => changed[0] = another_override(&group[0], Some("1")),
        "idle_override" => changed[0] = another_override(&group[0], None),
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

/// The documents whose next plan is forged. An alias as marker would be taken at the second check.
static ASKED: Mutex<BTreeSet<Uuid>> = Mutex::new(BTreeSet::new());

/// Has the next command on `document` checked with every plan of [`assembly`] before its own.
pub(super) fn ask(document: Uuid) {
    ASKED.lock().unwrap().insert(document);
}

pub(super) fn asked(op: &Operation) -> bool {
    ASKED.lock().unwrap().remove(&op.place().0)
}

/// Every plan that must not pass for `op`, whose own plan is `group`.
pub(super) fn plans(
    view: &project::ProjectView,
    op: &Operation,
    group: &[Change],
) -> Vec<(String, Vec<Change>)> {
    let mut forged = beside(view, group);
    if matches!(op, Operation::AssemblyEdit { .. }) {
        forged.extend(assembly(view, group));
    }
    forged
}

/// Plans that write an Assembly and model in one of its parts, or model in two parts.
fn beside(view: &project::ProjectView, group: &[Change]) -> Vec<(String, Vec<Change>)> {
    let own = group.iter().find_map(|change| match change {
        Change::Transaction { id, .. } => Some(id),
        _ => None,
    });
    let own = own.expect("a command writes into data");
    let mut extra = Vec::new();
    for part in view.open_data_by_type::<ModelingModule>() {
        let step = &part.persistent.steps()[0];
        let new_name = format!("{}x", step.name);
        let rename = Part::Rename(Rename {
            id: step.id,
            new_name,
        });
        let parameter = Part::SetParameter(Parameter::new("smuggled", "1 mm"));
        extra.extend([rename, parameter].map(|tx| {
            (
                part.id,
                Change::new_transaction::<ModelingModule>(part.id, tx),
            )
        }));
    }
    for assembly in view.open_data_by_type::<AssemblyModule>() {
        let item = &assembly.persistent.instances()[0];
        let change = InstanceChange::SetGrounded(!item.grounded);
        let ground = A::EditInstance {
            id: item.id,
            change,
        };
        let parameter = A::SetParameter(Parameter::new("smuggled", "1 mm"));
        extra.extend([ground, parameter].map(|tx| {
            (
                assembly.id,
                Change::new_transaction::<AssemblyModule>(assembly.id, tx),
            )
        }));
    }
    let extra = extra.into_iter().filter(|(data, _)| data != own);
    let plans = extra.flat_map(|(_, write)| {
        let what = format!("{write:?}");
        let last = group.iter().cloned().chain([write.clone()]).collect();
        let first = [write.clone()].into_iter().chain(group.iter().cloned());
        [
            (format!("{what} last"), last),
            (format!("{what} first"), first.collect()),
            (format!("only {what}"), vec![write]),
        ]
    });
    plans.collect()
}

/// `tx` with something else in what it states, once for each part of that.
fn restated(tx: &A) -> Vec<A> {
    let instance = |id: Uuid, change| A::EditInstance { id, change };
    let joint = |id: Uuid, change| A::EditJoint { id, change };
    let pattern = |id: Uuid, change| A::EditPattern { id, change };
    match tx.clone() {
        A::EditInstance { id, change } => match change {
            InstanceChange::SetPlacement(mut at) => {
                at.translation[0] += 1.;
                vec![instance(id, InstanceChange::SetPlacement(at))]
            }
            InstanceChange::SetPosition(at) => {
                let [mut angle, mut other, mut deeper] = [at.clone(), at.clone(), at];
                angle.value = Some(angle.value.unwrap_or_default() + 1.);
                other.joint = Uuid::from_u128(77);
                deeper.path.push(Uuid::from_u128(77));
                let positions = [angle, other, deeper].into_iter();
                let positions = positions.map(InstanceChange::SetPosition);
                positions.map(|change| instance(id, change)).collect()
            }
            InstanceChange::SetExpression(number, Some(mut formula)) => {
                formula.text += " + 1";
                let change = InstanceChange::SetExpression(number, Some(formula));
                vec![instance(id, change)]
            }
            _ => Vec::new(),
        },
        A::EditJoint { id, change } => match change {
            JointChange::SetAngle(angle) => vec![joint(id, JointChange::SetAngle(angle + 1.))],
            JointChange::SetFirst(Some(mut snap)) => {
                snap.on = None;
                vec![joint(id, JointChange::SetFirst(Some(snap)))]
            }
            _ => Vec::new(),
        },
        A::EditMotionLink {
            id,
            change: MotionLinkChange::SetMotion(motion),
        } => (0..2)
            .filter_map(|side| {
                let mut motion = motion.clone();
                motion.sides[side].as_mut()?.per += 1.;
                let change = MotionLinkChange::SetMotion(motion);
                Some(A::EditMotionLink { id, change })
            })
            .collect(),
        A::AddPattern(mut made) => {
            made.name.push('x');
            vec![A::AddPattern(made)]
        }
        A::EditPattern { id, change } => match change {
            InstancePatternChange::SetCount(count) => {
                vec![pattern(id, InstancePatternChange::SetCount(count + 1))]
            }
            InstancePatternChange::SetSpacing(spacing) => {
                vec![pattern(id, InstancePatternChange::SetSpacing(spacing + 1.))]
            }
            _ => Vec::new(),
        },
        A::AddInstance(mut item) => {
            item.placement.translation[0] += 1.;
            vec![A::AddInstance(item)]
        }
        A::AddInlinePart(mut part) => {
            part.name.push('x');
            vec![A::AddInlinePart(part)]
        }
        A::SetParameter(mut parameter) => {
            parameter.expression.text += " + 1";
            vec![A::SetParameter(parameter)]
        }
        _ => Vec::new(),
    }
}

/// Plans of the right items that leave out, change or add a write a declaration has to let pass.
fn assembly(view: &project::ProjectView, group: &[Change]) -> Vec<(String, Vec<Change>)> {
    let own = group.iter().find_map(Change::transaction::<AssemblyModule>);
    let (data, _) = own.expect("the command writes its assembly");
    let own = own.filter(|_| group.len() == 1);
    let assembly = view.open_data_by_id::<AssemblyModule>(data).unwrap();
    let assembly = assembly.persistent;
    let mut forged = Vec::new();
    for (index, write) in group.iter().enumerate() {
        let mut less = group.to_vec();
        less.remove(index);
        forged.push((format!("write {index} left out"), less));
        let written = write.transaction::<AssemblyModule>();
        for tx in written.map_or_else(Vec::new, |(_, tx)| restated(tx)) {
            let mut other = group.to_vec();
            other[index] = Change::new_transaction::<AssemblyModule>(data, tx);
            forged.push((format!("write {index} restated"), other));
        }
    }
    let mut extra = Vec::new();
    for item in assembly.instances() {
        let edit = |change| A::EditInstance {
            id: item.id,
            change,
        };
        let mut placement = item.placement;
        placement.translation[2] += 3.;
        extra.push(edit(InstanceChange::SetPlacement(placement)));
        let number = assembly_module::number::Number::Position(1);
        extra.push(edit(InstanceChange::SetExpression(number, None)));
    }
    for joint in assembly.joints() {
        let edit = |change| A::EditJoint {
            id: joint.id,
            change,
        };
        extra.push(edit(JointChange::SetAngle(joint.angle_deg + 3.)));
        let number = assembly_module::number::Number::Angle;
        extra.push(edit(JointChange::SetExpression(number, None)));
    }
    for tx in extra {
        let what = format!("{tx:?} added");
        let write = Change::new_transaction::<AssemblyModule>(data, tx);
        forged.push((what, group.iter().cloned().chain([write.clone()]).collect()));
        // This is all a cleared formula writes.
        if own.is_none_or(|(_, tx)| write.transaction::<AssemblyModule>() != Some((data, tx))) {
            forged.push(("only that write".into(), vec![write]));
        }
    }
    forged
}

//! Assembly edits may carry the positions and joint values from the same
//! solve. They never authorize changing another placement's source or inputs.
use super::{Assembly as Tx, AssemblyModule, Change, ProjectView, Uuid};
use assembly_module::{
    assembly::{InstanceChange as I, InstanceTarget},
    joint::{JointChange as J, Snap},
    motion_link::MotionLinkChange as L,
};
use desktop_mcp::policy::{
    assembly_edit::{Edit, SnapSide, Target},
    Selection, SelectionKind,
};
use modeling_module::{
    expression::{Expression, Parameter, ParameterOverrides, Units},
    persistent_data::{PersistentData, TypedNote},
    snap::SnapGeometry,
    ModelingModule,
};
use project::DataId;

fn snap_matches(snap: &Snap, target: &Target, picks: &[Selection]) -> bool {
    if target.id() != Some(snap.instance) {
        return false;
    }
    let pick = picks.iter().find(|p| p.path == [snap.instance]);
    matches!(
        (pick.map(|p| p.kind), &snap.at),
        (None, SnapGeometry::Origin { .. })
            | (
                Some(SelectionKind::Face),
                SnapGeometry::FaceCenter(_)
                    | SnapGeometry::CylinderAxis(_)
                    | SnapGeometry::SphereCenter(_)
            )
            | (Some(SelectionKind::Edge), SnapGeometry::CircleCenter(_))
    )
}

// The request contains the typed expression. History has only the fitted
// value, which can legitimately differ after a unit conversion.
pub(super) fn override_effect(
    part: &PersistentData,
    before: &PersistentData,
    outer: &[Parameter],
    source: &Parameter,
    next: &ParameterOverrides,
) -> bool {
    let mut others = next.clone();
    let changed = others.remove(&source.id);
    let value = changed.as_ref().unwrap_or(&source.expression);
    if source.id.is_nil()
        || changed.is_some() && (value == &source.expression || value.units != Units::default())
        || part
            .check_override(source.id, value, &others, outer)
            .is_err()
    {
        return false;
    }
    let after = part.overridden(next);
    // A changed or restored reader can make another override ambiguous.
    // Existing unrelated conflicts must not prevent a repair.
    for set in after
        .parameters()
        .iter()
        .filter(|p| next.contains_key(&p.id))
    {
        if design_tools::assembly_edit::override_unit_conflict(&after, set, outer)
            && (set.id == source.id
                || !design_tools::assembly_edit::override_unit_conflict(before, set, outer))
        {
            return false;
        }
    }
    if changed.is_some() {
        let reads = after.parameter_reads(outer, None);
        let Some(set) = after.parameters().iter().find(|p| p.id == source.id) else {
            return false;
        };
        if let Some(unit) = reads.unit_in_place(Some(&set.name), set, reads.scope()) {
            if !value
                .evaluate(unit, reads.scope())
                .is_ok_and(|v| v.is_finite() && unit.size_refusal(v).is_none())
            {
                return false;
            }
        }
    }
    design_tools::part_edit::check_budget_with_host(before, &after, outer).is_ok()
}

fn instance_edit(view: &ProjectView, data: DataId, edit: &Edit, id: Uuid, change: &I) -> bool {
    match (edit, change) {
        (Edit::RenameInstance { instance, name }, I::Rename(value)) => {
            instance.id() == Some(id) && name.trim() == value
        }
        (Edit::Move { instance, .. }, I::MoveNumbers(_) | I::SetExpression(_, None))
        | (Edit::Ground { instance, .. }, I::SetPlacement(_) | I::SetExpression(_, None)) => {
            instance.id() == Some(id)
        }
        (Edit::Ground { instance, grounded }, I::SetGrounded(value)) => {
            instance.id() == Some(id) && grounded == value
        }
        (
            Edit::SetOverride {
                instance,
                parameter,
                ..
            }
            | Edit::ResetOverride {
                instance,
                parameter,
            },
            I::SetOverrides(next),
        ) => {
            let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) else {
                return false;
            };
            let Some(item) = assembly.persistent.instance(id) else {
                return false;
            };
            let Some(data) = view.open_data_by_id::<ModelingModule>(item.source) else {
                return false;
            };
            let part = data.persistent;
            let mut matching = part.parameters().iter().filter(|p| p.id == *parameter);
            let (Some(source), None) = (matching.next(), matching.next()) else {
                return false;
            };
            let before = part.overridden(&item.overrides);
            let outer = model_cache::outer_parameters(view, item.source);
            let mut expected = item.overrides.clone();
            expected.remove(parameter);
            // Fitting the expression to the source units can clear the override.
            if let Edit::SetOverride { expression, .. } = edit {
                let typed = Parameter {
                    expression: Expression::new(expression.trim(), Units::default()),
                    ..source.clone()
                };
                let fitted = before.fitting(&typed, &outer, None);
                if matches!(fitted.note, Some(TypedNote::ReadAs { .. })) {
                    return false;
                }
                let value = fitted.expression;
                if value != source.expression {
                    expected.insert(*parameter, value);
                }
            }
            instance.id() == Some(id)
                && expected == *next
                && item.overrides != *next
                && override_effect(part, &before, &outer, source, next)
        }
        (Edit::Move { .. }, I::SetPlacement(_))
        | (
            Edit::RemoveInstance { .. } | Edit::RemoveJoint { .. },
            I::MoveNumbers(_) | I::SetPosition(_) | I::SetExpression(_, None),
        ) => true,
        (_, I::SetPlacement(_) | I::SetPosition(_)) => solves(edit),
        _ => false,
    }
}

fn joint_edit(edit: &Edit, id: Uuid, change: &J) -> bool {
    match (edit, change) {
        (Edit::RenameJoint { joint, name }, J::Rename(value)) => {
            joint.id() == Some(id) && name.trim() == value
        }
        (
            Edit::RepickSnap {
                joint,
                side,
                instance,
                picks,
            },
            J::SetFirst(_) | J::SetSecond(_),
        ) => {
            joint.id() == Some(id)
                && match (side, change) {
                    (SnapSide::First, J::SetFirst(Some(s)))
                    | (SnapSide::Second, J::SetSecond(Some(s))) => snap_matches(s, instance, picks),
                    _ => false,
                }
        }
        (
            Edit::ChangeJointKind { joint, .. },
            J::SetKind(_) | J::SetExpression(_, None) | J::Rename(_),
        )
        | (Edit::SetAxis { joint, .. }, J::SetAxis(_))
        | (Edit::FlipJoint { joint }, J::SetFlip(_))
        | (Edit::SetLimit { joint, .. } | Edit::ClearLimit { joint, .. }, J::SetLimits(_)) => {
            joint.id() == Some(id)
        }
        (Edit::SolveTogether { .. }, J::SetTogether(true))
        | (
            Edit::RemoveInstance { .. } | Edit::RemoveJoint { .. },
            J::SetAngle(_) | J::SetOffset(_) | J::SetSwing(_) | J::SetExpression(_, None),
        ) => true,
        (_, J::SetAngle(_) | J::SetOffset(_) | J::SetSwing(_)) => solves(edit),
        _ => false,
    }
}

const fn solves(edit: &Edit) -> bool {
    matches!(
        edit,
        Edit::CreateJoint { .. }
            | Edit::RepickSnap { .. }
            | Edit::ChangeJointKind { .. }
            | Edit::SetAxis { .. }
            | Edit::FlipJoint { .. }
            | Edit::SetLimit { .. }
            | Edit::ClearLimit { .. }
            | Edit::DriveJoint { .. }
            | Edit::SolveTogether { .. }
            | Edit::CreateLink { .. }
            | Edit::ReverseLink { .. }
    )
}

pub(super) fn matches(view: &ProjectView, edit: &Edit, seed: Uuid, group: &[Change]) -> bool {
    if matches!(
        edit,
        Edit::CreateExplosion { .. }
            | Edit::AddStep { .. }
            | Edit::EditStep { .. }
            | Edit::RemoveStep { .. }
            | Edit::RenameExplosion { .. }
            | Edit::SetTrails { .. }
    ) {
        return super::explosions::matches(view, edit, seed, group);
    }
    if matches!(
        edit,
        Edit::SetOverride { .. }
            | Edit::ResetOverride { .. }
            | Edit::RenameInstance { .. }
            | Edit::RenameJoint { .. }
            | Edit::RenameLink { .. }
            | Edit::Insert { .. }
            | Edit::RemoveLink { .. }
    ) && group.len() != 1
    {
        return false;
    }
    group.iter().all(|change| {
        let Some((data, tx)) = change.transaction::<AssemblyModule>() else {
            return false;
        };
        match tx {
            Tx::AddInstance(i) => {
                let Edit::Insert {
                    source_document, ..
                } = edit
                else {
                    return false;
                };
                let source = source_document
                    .id()
                    .and_then(|d| view.open_document(project::DocumentId::from_uuid(d)));
                source.is_some_and(|doc| doc.primary() == i.source)
                    && i.id == seed
                    && i.origin.is_none()
                    && i.target == InstanceTarget::Whole
                    && i.overrides.is_empty()
                    && i.flexible.is_none()
            }
            Tx::EditInstance { id, change } => instance_edit(view, data, edit, *id, change),
            Tx::RemoveInstance(id) => {
                matches!(edit, Edit::RemoveInstance {instance} if instance.id() == Some(*id))
            }
            Tx::AddJoint(j) => matches!(edit, Edit::CreateJoint {first, second, picks, flip, ..}
                if j.id == seed && j.flip == *flip
                    && j.first.as_ref().is_some_and(|s| snap_matches(s, first, picks))
                    && j.second.as_ref().is_some_and(|s| snap_matches(s, second, picks))),
            Tx::EditJoint { id, change } => joint_edit(edit, *id, change),
            Tx::RemoveJoint(id) => {
                matches!(edit, Edit::RemoveInstance { .. })
                    || matches!(edit, Edit::RemoveJoint {joint} if joint.id() == Some(*id))
            }
            Tx::AddMotionLink(link) => matches!(edit, Edit::CreateLink { .. }) && link.id == seed,
            Tx::EditMotionLink { id, change } => match (edit, change) {
                (Edit::RenameLink { link, name }, L::Rename(value)) => {
                    link.id() == Some(*id) && name.trim() == value
                }
                (Edit::ReverseLink { link }, L::SetMotion(_)) => link.id() == Some(*id),
                _ => false,
            },
            Tx::RemoveMotionLink(id) => {
                matches!(edit, Edit::RemoveLink {link} if link.id() == Some(*id))
            }
            _ => false,
        }
    })
}

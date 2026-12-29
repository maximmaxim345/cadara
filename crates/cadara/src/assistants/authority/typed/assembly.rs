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
use modeling_module::snap::SnapGeometry;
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
            let mut expected = item.overrides.clone();
            expected.remove(parameter);
            // Fitting the expression to the source units can clear the override.
            if matches!(edit, Edit::SetOverride { .. }) {
                if let Some(value) = next.get(parameter) {
                    expected.insert(*parameter, value.clone());
                }
            }
            instance.id() == Some(id) && expected == *next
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

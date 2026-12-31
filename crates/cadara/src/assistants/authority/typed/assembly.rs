//! Assembly edits may carry the positions and joint values from the same
//! solve. They never authorize changing another placement's source or inputs.
use super::{Assembly as Tx, AssemblyModule, Change, ProjectView, Uuid};
use assembly_module::{
    assembly::{InstanceChange as I, InstanceTarget},
    joint::{JointChange as J, Snap},
};
use desktop_mcp::policy::{
    assembly_edit::{Edit, Target},
    Selection, SelectionKind,
};
use modeling_module::{
    expression::{Expression, ExpressionError, Parameter, ParameterOverrides, Units},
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
    // A fault of the Part's own formula is there with or without the reset.
    let refused = part.check_override(source.id, value, &others, outer);
    let holds = changed.is_none() && !matches!(refused, Err(ExpressionError::Cycle(_)));
    if source.id.is_nil()
        || changed.is_some() && (value == &source.expression || value.units != Units::default())
        || refused.is_err() && !holds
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

/// Whether `next` only leaves out the override of a parameter the Part no longer has, which
/// changes no build.
pub(super) fn drops_unused(
    part: &PersistentData,
    old: &ParameterOverrides,
    next: &ParameterOverrides,
    parameter: Uuid,
) -> bool {
    let mut rest = old.clone();
    rest.remove(&parameter).is_some()
        && rest == *next
        && part.parameters().iter().all(|p| p.id != parameter)
}

/// The request states one parameter. Fit it again and compare the whole table.
fn overrides_match(
    view: &ProjectView,
    data: DataId,
    edit: &Edit,
    id: Uuid,
    next: &ParameterOverrides,
) -> bool {
    let (Edit::SetOverride { parameter, .. } | Edit::ResetOverride { parameter, .. }) = edit else {
        return false;
    };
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
    let source = match (matching.next(), matching.next()) {
        (Some(source), None) => source,
        (None, _) => {
            return matches!(edit, Edit::ResetOverride { .. })
                && drops_unused(part, &item.overrides, next, *parameter);
        }
        _ => return false,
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
    expected == *next
        && item.overrides != *next
        && override_effect(part, &before, &outer, source, next)
}

/// Beyond the declared items and fields: an added part comes whole and without
/// inputs of its own, a snap sits on the kind of geometry the command picks,
/// and an override is the typed value and fits the part.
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
    group.iter().all(|change| {
        let Some((data, tx)) = change.transaction::<AssemblyModule>() else {
            return false;
        };
        match tx {
            Tx::AddInstance(i) => {
                i.origin.is_none()
                    && i.target == InstanceTarget::Whole
                    && i.overrides.is_empty()
                    && i.flexible.is_none()
            }
            Tx::EditInstance {
                id,
                change: I::SetOverrides(next),
            } => overrides_match(view, data, edit, *id, next),
            Tx::AddJoint(j) => matches!(edit, Edit::CreateJoint {first, second, picks, ..}
                if j.first.as_ref().is_some_and(|s| snap_matches(s, first, picks))
                    && j.second.as_ref().is_some_and(|s| snap_matches(s, second, picks))),
            Tx::EditJoint {
                change: J::SetFirst(snap) | J::SetSecond(snap),
                ..
            } => matches!(edit, Edit::RepickSnap {instance, picks, ..}
                if snap.as_ref().is_some_and(|s| snap_matches(s, instance, picks))),
            _ => true,
        }
    })
}

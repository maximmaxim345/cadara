//! Evidence from the accepted assembly, rebuilt without the tool draft.
use super::{
    joints::number, problem, target, Assembly, BTreeSet, BuiltAssembly, Edit, Error, Failures,
    Target, Uuid, Value,
};
use assembly_module::{
    explosion::{ExplodeStep, Places},
    interference::{compare, Overlap, Piece, CONTACT_TOLERANCE},
    joint::JointAxis,
};
use design_commands::assembly_edit::{first_explosion_step, MAX_STEP_INSTANCES};
use modeling_module::occurrence::placement;
use serde_json::json;
use std::{cell::LazyCell, collections::BTreeMap};

fn differences<'a, T: PartialEq>(
    out: &mut BTreeSet<Uuid>,
    a: &'a [T],
    b: &'a [T],
    key: impl Fn(&T) -> Uuid,
) {
    let by_id = |items: &'a [T]| {
        items
            .iter()
            .map(|i| (key(i), i))
            .collect::<BTreeMap<_, _>>()
    };
    let (a, b) = (by_id(a), by_id(b));
    out.extend(
        a.keys()
            .chain(b.keys())
            .filter(|id| a.get(id) != b.get(id))
            .copied(),
    );
}

pub(super) fn changes(
    a: &Assembly,
    b: &Assembly,
    before: &BuiltAssembly,
    after: &BuiltAssembly,
) -> BTreeSet<Uuid> {
    let mut ids = BTreeSet::new();
    differences(&mut ids, a.instances(), b.instances(), |i| i.id);
    differences(&mut ids, a.joints(), b.joints(), |j| j.id);
    differences(&mut ids, a.patterns(), b.patterns(), |p| p.id);
    differences(&mut ids, a.motion_links(), b.motion_links(), |l| l.id);
    differences(&mut ids, a.explosions(), b.explosions(), |e| e.id);
    for view in b.explosions() {
        if ids.contains(&view.id) {
            let previous = a.explosion(view.id).map_or(&[][..], |e| e.steps.as_slice());
            differences(&mut ids, previous, &view.steps, |step| step.id);
        }
    }
    let (start, end) = (before.places(), after.places());
    ids.extend(
        start
            .keys()
            .chain(end.keys())
            .filter(|id| start.get(id) != end.get(id))
            .copied(),
    );
    ids
}

pub(super) fn failed_placement(built: &BuiltAssembly, failures: &Failures, id: Uuid) -> bool {
    built.instance_errors.iter().any(|(item, _)| *item == id)
        || built.failures.iter().any(|e| e.instance == id)
        || failures
            .placements()
            .chain(failures.omitted_placements())
            .any(|item| item == id)
}

fn comparison(
    built: &BuiltAssembly,
    failures: &Failures,
    pair: &[Target; 2],
) -> Result<Value, Error> {
    let ids = [target(&pair[0])?, target(&pair[1])?];
    if ids[0] == ids[1] {
        return Err(Error::Invalid);
    }
    let pieces = built.standing_parts();
    let part = |id| {
        if failed_placement(built, failures, id) {
            return Err(problem(texts::untranslated(
                "Cannot compare an incomplete placement. Inspect its source.",
            )));
        }
        let mut found = pieces.iter().filter(|o| o.id == id);
        let item = found.next().ok_or(Error::Stale)?;
        if found.next().is_some() {
            return Err(Error::Invalid);
        }
        Ok(Piece::from(item))
    };
    let mut value = match compare(&part(ids[0])?, &part(ids[1])?) {
        Overlap::Clear(gap) => {
            json!({"status":"gap","gap_mm":gap.distance,"lower_bound_mm":gap.least,"ends_mm":gap.ends})
        }
        Overlap::Contact(at) => json!({"status":"contact","point_mm":at}),
        Overlap::Interference { volume, .. } => {
            json!({"status":"interference","volume_mm3":volume})
        }
        Overlap::Failed | Overlap::BrokeDown => json!({"status":"incomplete"}),
    };
    value["placements"] = json!(ids);
    value["contact_tolerance_mm"] = json!(CONTACT_TOLERANCE);
    Ok(value)
}

const fn axis(value: JointAxis) -> &'static str {
    match value {
        JointAxis::X => "x",
        JointAxis::Y => "y",
        JointAxis::Z => "z",
    }
}

pub(super) fn result(
    document: Uuid,
    id: Uuid,
    assembly: &Assembly,
    built: &BuiltAssembly,
    failures: &Failures,
    edit: &Edit,
    changed: &BTreeSet<Uuid>,
) -> Result<Value, Error> {
    if changed.len() > 256 {
        return Err(Error::TooLarge);
    }
    let mut result = json!({"document":document,"id":id,"changed_ids":changed});
    let explosion = match edit {
        Edit::CreateExplosion { .. } => Some((id, Some(first_explosion_step(id)))),
        Edit::RenameExplosion { .. } | Edit::SetTrails { .. } => Some((id, None)),
        Edit::AddStep { explosion, .. }
        | Edit::EditStep { explosion, .. }
        | Edit::RemoveStep { explosion, .. } => Some((target(explosion)?, Some(id))),
        _ => None,
    };
    if let Some((view, step)) = explosion {
        let view = assembly.explosion(view).ok_or(Error::Failed)?;
        result["explosion"] = json!(view.id);
        result["step_count"] = json!(view.steps.len());
        result["trails"] = json!(view.trails);
        if let Some(step) = step {
            result["step"] = json!(step);
        }
    }
    let mut poses = Vec::new();
    let mut joints = Vec::new();
    let mut inspect = changed.clone();
    inspect.insert(id);
    for joint in assembly
        .joints()
        .iter()
        .filter(|j| changed.contains(&j.id) || j.id == id)
    {
        inspect.extend(
            built
                .joint_moves
                .iter()
                .find(|(j, _)| *j == joint.id)
                .and_then(|(_, part)| *part),
        );
        joints.push(joint_state(joint, built));
    }
    for item in inspect {
        if let Some(at) = built.placement(item) {
            let at = placement(&at);
            poses.push(json!({"instance":item,"translation_mm":at.translation,"rotation_deg":at.rotation_deg}));
        }
    }
    result["joints"] = json!(joints);
    result["solved_placements"] = json!(poses);
    if let Edit::DriveJoint {
        field,
        value,
        check_pair,
        ..
    } = edit
    {
        let reached = built.stands(id).ok_or(Error::Failed)?.get(number(*field));
        result["motion"] = json!({"field":field,"requested":value,"reached":reached});
        if let Some(pair) = check_pair {
            result["comparison"] = comparison(built, failures, pair)?;
        }
    }
    Ok(result)
}

fn pose(at: nalgebra::Isometry3<f64>) -> Value {
    let place = placement(&at);
    json!({"translation_mm":place.translation,"rotation_deg":place.rotation_deg})
}

fn joint_state(joint: &assembly_module::joint::Joint, built: &BuiltAssembly) -> Value {
    use assembly_module::tool::joint::kind_label;
    use design_commands::text;
    let id = joint.id;
    let moves = built
        .joint_moves
        .iter()
        .find(|(j, _)| *j == id)
        .and_then(|(_, part)| *part);
    let at = built.stands(id);
    let limits = joint.limits;
    let snap = |snap: &assembly_module::joint::Snap| {
        json!({"instance":snap.instance,"kind":super::picks::kind(&snap.at),
        "frame":snap.frame(&built.model).map(pose),
        "origin":matches!(snap.at,modeling_module::snap::SnapGeometry::Origin{..})})
    };
    let failure = built
        .joint_errors
        .iter()
        .find(|(j, _)| *j == id)
        .map(|(_, e)| super::joint_error(e).to_string());
    let by_position = built
        .joint_warnings
        .iter()
        .filter(|(j, _)| *j == id)
        .map(|(_, n)| *n)
        .collect::<Vec<_>>();
    json!({"joint":id,"name":text(&joint.name),"kind":kind_label(joint.kind).to_ascii_lowercase(),
        "first":joint.first.as_deref().map(snap),"second":joint.second.as_deref().map(snap),
        "moving_instance":moves,"axis":axis(joint.axis),"flip":joint.flip,"across_axes":joint.axis.across().map(axis),
        "motion_frame":built.joint_axis(id).map(pose),"ball":built.joint_ball(id).map(|b|json!({"frame":pose(b.frame),"reversed":b.reversed})),
        "stored":{"angle_deg":joint.angle_deg,"offset_xyz_mm":joint.offset,"tilt_deg":joint.swing.tilt_deg,"direction_deg":joint.swing.direction_deg},
        "angle_deg":at.map(|v|v.angle_deg),"offset_mm":at.map(|v|v.offset),"across_mm":at.map(|v|v.across),
        "tilt_deg":at.map(|v|v.swing.tilt_deg),"direction_deg":at.map(|v|v.swing.direction_deg),
        "limits":{"angle_deg":limits.angle,"offset_mm":limits.offset,"across_mm":limits.across,"max_tilt_deg":limits.tilt},
        "error":failure,"snaps_found_by_position":by_position})
}

fn step_state(view: Uuid, step: &ExplodeStep, places: &Places) -> Value {
    let instances = step
        .instances
        .iter()
        .take(MAX_STEP_INSTANCES)
        .copied()
        .collect::<Vec<_>>();
    let truncated = instances.len() < step.instances.len();
    let complete = !truncated
        && !instances.is_empty()
        && instances.iter().all(|id| places.contains_key(id))
        && step.along.of.is_none_or(|id| places.contains_key(&id));
    // Even spacing gives different translations to parts at different heights.
    let translation: Option<[f64; 3]> = step
        .shift(places)
        .filter(|_| complete && !step.evenly)
        .map(Into::into);
    json!({"explosion":view, "step":step.id, "instances":instances,
        "instance_count":step.instances.len(), "instances_truncated":truncated, "references_complete":complete,
        "translation_mm":translation, "direction_of":step.along.of,
        "distance_mm":step.distance, "evenly":step.evenly})
}

pub(super) fn page(
    view: &project::ProjectView,
    assembly: &Assembly,
    built: &BuiltAssembly,
    failures: &Failures,
    offset: usize,
) -> Value {
    use assembly_module::{freedom::Freedom, names::instance_name, number::Number};
    use design_commands::{text, PAGE_SIZE};
    let instances=assembly.instances().iter().map(|item| {
        let source = view.owner_of(item.source).filter(|owner|view.open_document(*owner).is_some_and(|doc|doc.primary()==item.source));
        let freedom = match built.freedom(item.id) {
            Freedom::Held => json!({"kind":"held"}),
            Freedom::Free{root} => json!({"kind":"free","root":root}),
            Freedom::Joint{joint,..} => json!({"kind":"joint","joint":joint}),
            Freedom::Linkage{joint,..} => json!({"kind":"linkage","joint":joint}),
        };
        json!({"instance":item.id,"name":text(&instance_name(view,assembly.instances(),item.id)),
            "override_count":item.overrides.len(),"grounded":item.grounded,"freedom":freedom,"source_document":source,
            "stored":{"translation_mm":item.placement.translation,"rotation_deg":item.placement.rotation_deg},
            "solved":built.placement(item.id).map(pose),
            "failed":failed_placement(built, failures, item.id)})
    });
    let joints = assembly
        .joints()
        .iter()
        .map(|joint| joint_state(joint, built));
    let links = assembly.motion_links().iter().map(|link| {
        let sides = link.motion.sides.map(|s| {
            s.map(|side| {
                json!({"joint":side.joint,
            "field":if side.number==Number::Angle {"angle_deg"} else {"offset_mm"},
            "per":side.per,"at":side.at})
            })
        });
        json!({"link":link.id,"name":text(&link.name),"reversed":link.motion.reversed,"sides":sides,
            "failed":built.link_errors.iter().any(|(id,_)|*id==link.id)})
    });
    let overrides = assembly.instances().iter().flat_map(|item| {
        item.overrides.iter().map(move |(parameter, value)| {
            json!({"override_of":item.id,"parameter":parameter,"expression":text(&value.text),
                "length_unit":value.units.length.suffix(),"angle_unit":value.units.angle.suffix()})
        })
    });
    let places = LazyCell::new(|| built.places());
    let explosions = assembly.explosions().iter().flat_map(|view| {
        let header = json!({"explosion":view.id, "name":text(&view.name),
            "step_count":view.steps.len(), "trails":view.trails});
        std::iter::once(header).chain(
            view.steps
                .iter()
                .map(|step| step_state(view.id, step, &places)),
        )
    });
    let mut items = instances
        .chain(joints)
        .chain(links)
        .chain(overrides)
        .chain(explosions)
        .skip(offset)
        .take(PAGE_SIZE + 1)
        .collect::<Vec<_>>();
    let next = (items.len() > PAGE_SIZE).then(|| offset + PAGE_SIZE);
    items.truncate(PAGE_SIZE);
    json!({"items":items,"next_offset":next,"solves_together":assembly.solves_together()})
}

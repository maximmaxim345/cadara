//! Evidence from the accepted assembly, rebuilt without the tool draft.
use super::{
    input,
    joints::number,
    parameters::{field_of, number_of},
    problem, target, Assembly, BTreeSet, BuiltAssembly, Edit, Error, Failures, Held, ProjectView,
    Target, Uuid, Value,
};
use crate::part_edit::quantity;
use assembly_module::{
    assembly::{InlinePart, Instance},
    explosion::{ExplodeStep, Places},
    gears::Misfit,
    interference::{compare, Overlap, Piece, CONTACT_TOLERANCE},
    joint::JointAxis,
    motion_link::MotionLink,
    number::{Expressions, Number, Numbered},
    pattern::{InstancePattern, InstancePatternKind, PlacedCopy},
    tool::parameters::ParameterTool,
    tool::{
        joint::kind_label,
        motion_link::LinkTeeth,
        positions::{moving_joints, MovingJoint},
    },
};
use design_commands::{
    assembly_edit::{
        first_explosion_step, first_placement, Field, MAX_COPIES, MAX_PATTERN_ITEMS,
        MAX_STEP_INSTANCES,
    },
    text, Limit,
};
use modeling_module::{
    expression::{is_literal, parameter_literal, Parameter, Values},
    number::Unit,
    occurrence::placement,
    operation::pattern::{AxisRef, WorldAxis},
};
use serde_json::json;
use std::{cell::LazyCell, collections::BTreeMap};
use texts::untranslated;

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
    differences(&mut ids, a.parts(), b.parts(), |p| p.data.uuid());
    differences(&mut ids, a.parameters(), b.parameters(), |p| p.id);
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
        return Err(input(untranslated(
            "A pair compares two different placements, and both are the same.",
        )));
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
        Overlap::Failed | Overlap::BrokeDown => {
            json!({"status":"incomplete","message":untranslated("The kernel could not measure what these two parts share. They may well cut into each other, so this is neither a contact nor a clear pair. Look at a section there, or check another position.")})
        }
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
        let what = untranslated("Items of an assembly one operation changes");
        return Err(Limit::new(what, 256, changed.len() as u64).into());
    }
    let mut result = json!({"document":document,"id":id,"changed_ids":changed});
    let explosion = match edit {
        Edit::CreateExplosion { .. } => Some((id, Some(first_explosion_step(id)))),
        Edit::RenameExplosion { .. }
        | Edit::SetTrails { .. }
        | Edit::DuplicateExplosion { .. }
        | Edit::SuggestExplosion { .. } => Some((id, None)),
        Edit::AddStep { explosion, .. }
        | Edit::EditStep { explosion, .. }
        | Edit::ReorderStep { explosion, .. }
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
        if matches!(
            edit,
            Edit::DuplicateExplosion { .. }
                | Edit::SuggestExplosion { .. }
                | Edit::ReorderStep { .. }
        ) {
            let steps = view.steps.iter().map(|step| step.id).collect::<Vec<_>>();
            result["name"] = json!(text(&view.name));
            result["step_ids"] = json!(steps);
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

const fn kind(kind: &InstancePatternKind) -> &'static str {
    match kind {
        InstancePatternKind::Linear { .. } => "linear",
        InstancePatternKind::Circular { .. } => "circular",
        InstancePatternKind::Holes { .. } => "holes",
    }
}

fn pattern_state(pattern: &InstancePattern, built: &BuiltAssembly) -> Value {
    let id = pattern.id;
    let axis = pattern.kind.axis();
    let line = axis.map(|axis| {
        let world = match axis.reference {
            AxisRef::World(WorldAxis::X) => Some("x"),
            AxisRef::World(WorldAxis::Y) => Some("y"),
            AxisRef::World(WorldAxis::Z) => Some("z"),
            _ => None,
        };
        json!({"world":world,"instance":axis.on,"flip":axis.flip})
    });
    let joint = match pattern.kind {
        InstancePatternKind::Holes { joint } => joint,
        InstancePatternKind::Linear { .. } | InstancePatternKind::Circular { .. } => None,
    };
    let errors = built.pattern_errors.iter();
    let mut errors = errors.filter(|(p, _)| *p == id);
    let error = errors.next_back().map(|(_, e)| e.to_string());
    let row = json!({"pattern":id,"name":text(&pattern.name),"kind":kind(&pattern.kind),
        "items":pattern.parts.iter().take(MAX_PATTERN_ITEMS).collect::<Vec<_>>(),
        "item_count":pattern.parts.len(),"axis":line,"count":pattern.kind.count(),
        "spacing_mm":pattern.value(Number::Spacing),"angle_deg":pattern.value(Number::Angle),
        "joint":joint,"copies":built.copies.iter().filter(|copy| copy.pattern == id).count(),
        "left_out":pattern.skipped.len(),"error":error,
        "axis_found_by_position":built.pattern_warnings.contains(&id)});
    with_formulas(row, &pattern.expressions)
}

/// The parts a build places for the patterns, which no command but those on copies takes.
fn copy_state(copy: &PlacedCopy, built: &BuiltAssembly) -> Value {
    json!({"copy":copy.id,"copy_pattern":copy.pattern,"of":copy.of,
        "solved":built.placement(copy.id).map(pose)})
}

/// The placements, joints and patterns listed for one parameter at most.
const MAX_USES: usize = 64;

const fn unit_name(unit: Unit) -> &'static str {
    match unit {
        Unit::Millimeter => "mm",
        Unit::Degree => "deg",
        _ => "scalar",
    }
}

/// A parameter with its value and the placements, joints and patterns that read it, also through
/// another parameter or a part modeled in the assembly.
fn parameter_state(tool: &ParameterTool<'_>, assembly: &Assembly, p: &Parameter) -> Value {
    let measured = quantity(&Values::new(assembly.parameters()), p).ok();
    let mut uses = tool.uses(&p.name);
    let inside = tool.reading_parts(&p.name);
    let placed = assembly.instances().iter();
    let placed = placed.filter(|i| inside.contains(&i.source) && !uses.contains(&i.id));
    let placed = placed.map(|i| i.id).collect::<Vec<_>>();
    uses.extend(placed);
    let count = uses.len();
    uses.truncate(MAX_USES);
    json!({"parameter":p.id,"name":text(&p.name),"expression":text(&p.expression.text),
        "length_unit":p.expression.units.length.suffix(),"angle_unit":p.expression.units.angle.suffix(),
        "unit":measured.map(|(unit,_)|unit_name(unit)),"value":measured.map(|(_,value)|value),
        "literal":is_literal(&p.expression.text),"used_by":uses,"use_count":count})
}

/// What a command leaves that the placements and joints of the result do not tell, `None` for other
/// commands. `before` is the
/// assembly it ran on.
pub(super) fn inputs(
    view: &project::ProjectView,
    before: &Assembly,
    (assembly, built): (&Assembly, &BuiltAssembly),
    edit: &Edit,
    id: Uuid,
) -> Option<(&'static str, Value)> {
    Some(match edit {
        Edit::AddParameter { .. } | Edit::EditParameter { .. } | Edit::RenameParameter { .. } => {
            let parameter = assembly.parameters().iter().find(|p| p.id == id)?;
            let tool = ParameterTool::new(view, assembly, None);
            ("parameter", parameter_state(&tool, assembly, parameter))
        }
        Edit::RemoveParameter { .. } => {
            let parameter = before.parameters().iter().find(|p| p.id == id)?;
            let value = parameter_literal(&parameter.name, before.parameters());
            (
                "removed_parameter",
                json!({"parameter":id,"name":text(&parameter.name),"replaced_by":value}),
            )
        }
        Edit::SetExpression { field, .. } | Edit::ClearExpression { field, .. } => {
            let number = number_of(*field);
            let (value, formula) = if let Some(i) = assembly.instance(id) {
                (i.value(number), i.expressions.get(number))
            } else if let Some(joint) = assembly.joint(id) {
                (joint.value(number), joint.expressions.get(number))
            } else {
                let pattern = assembly.pattern(id)?;
                (pattern.value(number), pattern.expressions.get(number))
            };
            let formula = formula.map(|e| text(&e.text));
            (
                "formula",
                json!({"field":field,"expression":formula,"value":value}),
            )
        }
        Edit::CreateLinearPattern { .. }
        | Edit::CreateCircularPattern { .. }
        | Edit::FillHoles { .. }
        | Edit::EditPattern { .. }
        | Edit::ChangePatternKind { .. }
        | Edit::FlipPattern { .. }
        | Edit::RenamePattern { .. }
        | Edit::LeaveOutCopies { .. }
        | Edit::RestoreCopies { .. } => {
            let mut row = pattern_state(assembly.pattern(id)?, built);
            let copies = built.copies.iter().filter(|copy| copy.pattern == id);
            let copies = copies.map(|copy| copy.id).take(MAX_COPIES);
            row["copy_ids"] = json!(copies.collect::<Vec<_>>());
            ("pattern", row)
        }
        Edit::CreateInline { .. } | Edit::RenameInline { .. } => {
            let mut parts = assembly.parts().iter();
            let part = parts.find(|part| part.data.uuid() == id)?;
            let mut row = inline_state(part, assembly);
            if matches!(edit, Edit::CreateInline { .. }) {
                row["instance"] = json!(first_placement(id));
            }
            ("inline_part", row)
        }
        Edit::SetFlexible { .. } => {
            let instance = assembly.instance(id)?;
            ("flexible", json!(instance.flexible.is_some()))
        }
        Edit::SetPosition {
            path, joint, field, ..
        }
        | Edit::ResetPosition {
            path, joint, field, ..
        } => {
            let instance = assembly.instance(id)?;
            let moving = moving_joints(view, instance).into_iter();
            let mut moving = moving.filter(|m| m.path == *path && m.own.id == *joint);
            let mut row = position_state(instance, &moving.next()?, built, Some(*field));
            if let Edit::SetPosition { value, .. } = edit {
                row["requested"] = json!(value);
            }
            ("position", row)
        }
        Edit::EditLink { .. } | Edit::UseTeeth { .. } | Edit::InterlockTeeth { .. } => {
            ("motion_link", link_state(assembly.motion_link(id)?, built))
        }
        Edit::TakeOutCopy { .. } | Edit::BreakUpPattern { .. } => {
            let own = assembly.instances().iter().map(|i| i.id);
            let own = own.filter(|id| before.instance(*id).is_none());
            let joints = assembly.joints().iter().map(|j| j.id);
            let joints = joints.filter(|id| before.joint(*id).is_none());
            let (own, joints) = (own.collect::<Vec<_>>(), joints.collect::<Vec<_>>());
            ("own_parts", json!({"instances":own,"joints":joints}))
        }
        _ => return None,
    })
}

/// Lists the formulas of a placement, a joint or a pattern in its row, which has none of this without them.
fn with_formulas(mut row: Value, expressions: &Expressions) -> Value {
    let formulas = expressions.iter().map(|(number, formula)| {
        json!({"field":field_of(*number),"expression":text(&formula.text),
            "length_unit":formula.units.length.suffix(),"angle_unit":formula.units.angle.suffix()})
    });
    let formulas = formulas.collect::<Vec<_>>();
    if !formulas.is_empty() {
        row["formulas"] = json!(formulas);
    }
    row
}

fn pose(at: nalgebra::Isometry3<f64>) -> Value {
    let place = placement(&at);
    json!({"translation_mm":place.translation,"rotation_deg":place.rotation_deg})
}

fn joint_state(joint: &assembly_module::joint::Joint, built: &BuiltAssembly) -> Value {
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
    let row = json!({"joint":id,"name":text(&joint.name),"kind":kind_label(joint.kind).to_ascii_lowercase(),
        "first":joint.first.as_deref().map(snap),"second":joint.second.as_deref().map(snap),
        "moving_instance":moves,"axis":axis(joint.axis),"flip":joint.flip,"across_axes":joint.axis.across().map(axis),
        "motion_frame":built.joint_axis(id).map(pose),"ball":built.joint_ball(id).map(|b|json!({"frame":pose(b.frame),"reversed":b.reversed})),
        "stored":{"angle_deg":joint.angle_deg,"offset_xyz_mm":joint.offset,"tilt_deg":joint.swing.tilt_deg,"direction_deg":joint.swing.direction_deg},
        "angle_deg":at.map(|v|v.angle_deg),"offset_mm":at.map(|v|v.offset),"across_mm":at.map(|v|v.across),
        "tilt_deg":at.map(|v|v.swing.tilt_deg),"direction_deg":at.map(|v|v.swing.direction_deg),
        "limits":{"angle_deg":limits.angle,"offset_mm":limits.offset,"across_mm":limits.across,"max_tilt_deg":limits.tilt},
        "error":failure,"snaps_found_by_position":by_position});
    with_formulas(row, &joint.expressions)
}

/// The gears two linked joints turn, with what keeps their teeth from meshing.
fn gears(link: &MotionLink, built: &BuiltAssembly) -> Option<Value> {
    let pair = built.gear_pair(&link.motion)?;
    let teeth = LinkTeeth::of(&link.motion, built)?;
    let (teeth, ratio) = match teeth {
        LinkTeeth::Used(now) => (now, "from_teeth"),
        LinkTeeth::Unused(now) => (now, "typed"),
        LinkTeeth::Changed { now, .. } => (now, "from_other_teeth"),
    };
    let misfit = pair.misfit().map(|misfit| match misfit {
        Misfit::Tilted(angle) => json!({"kind":"tilted","angle_deg":angle}),
        Misfit::Modules(modules) => json!({"kind":"modules","modules_mm":modules}),
        Misfit::Distance { is, needed } => {
            json!({"kind":"distance","distance_mm":is,"needed_mm":needed})
        }
        Misfit::FromRack { is, needed } => {
            json!({"kind":"distance_from_rack","distance_mm":is,"needed_mm":needed})
        }
        Misfit::Apart(distance) => json!({"kind":"apart","distance_mm":distance}),
    });
    Some(
        json!({"teeth":teeth,"ratio":ratio,"interlocked":pair.interlocked(),"misfit":misfit,
        "reversed_by_teeth":pair.rolls_reversed()}),
    )
}

fn link_state(link: &MotionLink, built: &BuiltAssembly) -> Value {
    let sides = link.motion.sides.map(|s| {
        s.map(|side| {
            json!({"joint":side.joint,
            "field":if side.number==Number::Angle {"angle_deg"} else {"offset_mm"},
            "per":side.per,"at":side.at})
        })
    });
    let mut row = json!({"link":link.id,"name":text(&link.name),"reversed":link.motion.reversed,"sides":sides,
        "failed":built.link_errors.iter().any(|(id,_)|*id==link.id)});
    if let Some(gears) = gears(link, built) {
        row["gears"] = gears;
    }
    row
}

/// Where the joint of `edit` stands in place of where it was asked to, `None` when it stands and is
/// saved as asked.
pub(super) fn held(
    view: &ProjectView,
    (assembly, built): (&Assembly, &BuiltAssembly),
    edit: &Edit,
    id: Uuid,
) -> Option<Held> {
    let (requested, saved, reached) = match edit {
        Edit::DriveJoint { field, value, .. } => {
            let saved = assembly.joint(id)?.value(number(*field))?;
            (*value, saved, built.stands(id)?.get(number(*field)))
        }
        Edit::SetPosition {
            path,
            joint,
            field,
            value,
            ..
        } => {
            let instance = assembly.instance(id)?;
            let mut moving = moving_joints(view, instance).into_iter();
            let moving = moving.find(|m| m.path == *path && m.own.id == *joint)?;
            let number = number(*field);
            let set = instance.flexible.as_ref();
            let set = set.and_then(|set| set.get(path, *joint, number));
            let reached = reached(instance, path, *joint, number, built);
            let [_, own] = moving.values(number);
            (*value, set.unwrap_or(own), reached.unwrap_or(own))
        }
        _ => return None,
    };
    // The solver gets this close to a number it reaches.
    let meets = |value: f64| (value - requested).abs() <= 1e-6;
    (!(meets(saved) && meets(reached))).then_some(Held { requested, reached })
}

/// Where the solver put `number` of the joint inside the placement. A placement standing as its
/// document has it needs no build of its own.
fn reached(
    instance: &Instance,
    path: &[Uuid],
    joint: Uuid,
    number: Number,
    built: &BuiltAssembly,
) -> Option<f64> {
    let inside = built.inside_at(instance.id, path)?;
    Some(inside.stands(joint)?.get(number))
}

/// A part modeled in the assembly, with how often it is placed.
fn inline_state(part: &InlinePart, assembly: &Assembly) -> Value {
    let placed = assembly.instances().iter();
    let placed = placed.filter(|item| item.source == part.data).count();
    json!({"inline_part":part.data.uuid(),"name":text(&part.name),"placements":placed})
}

/// Where a joint inside a flexible placement stands, `field` alone or each number it leaves free.
fn position_state(
    instance: &Instance,
    joint: &MovingJoint,
    built: &BuiltAssembly,
    field: Option<Field>,
) -> Value {
    let wanted = field.map(number);
    let numbers = joint
        .positions()
        .filter(|p| wanted.is_none_or(|n| n == p.number));
    let numbers = numbers.map(|position| {
        let [document, own] = joint.values(position.number);
        let set = instance.flexible.as_ref();
        let set = set.and_then(|set| set.get(&position.path, position.joint, position.number));
        let at = (&position.path, position.joint, position.number);
        let reached = reached(instance, at.0, at.1, at.2, built).unwrap_or(own);
        json!({"field":field_of(position.number),"document":document,"set":set,"reached":reached})
    });
    json!({"position_of":instance.id,"path":joint.path,"joint":joint.own.id,"name":text(&joint.name),
        "kind":kind_label(joint.own.kind).to_ascii_lowercase(),"numbers":numbers.collect::<Vec<_>>()})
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
    use assembly_module::{freedom::Freedom, names::instance_name};
    use design_commands::PAGE_SIZE;
    let instances=assembly.instances().iter().map(|item| {
        let source = view.owner_of(item.source).filter(|owner|view.open_document(*owner).is_some_and(|doc|doc.primary()==item.source));
        let freedom = match built.freedom(item.id) {
            Freedom::Held => json!({"kind":"held"}),
            Freedom::Free{root} => json!({"kind":"free","root":root}),
            Freedom::Joint{joint,..} => json!({"kind":"joint","joint":joint}),
            Freedom::Linkage{joint,..} => json!({"kind":"linkage","joint":joint}),
        };
        let mut row = json!({"instance":item.id,"name":text(&instance_name(view,assembly.instances(),item.id)),
            "override_count":item.overrides.len(),"grounded":item.grounded,"freedom":freedom,"source_document":source,
            "stored":{"translation_mm":item.placement.translation,"rotation_deg":item.placement.rotation_deg},
            "solved":built.placement(item.id).map(pose),
            "failed":failed_placement(built, failures, item.id)});
        if assembly.parts().iter().any(|part| part.data == item.source) {
            row["inline_part"] = json!(item.source.uuid());
        }
        if item.flexible.is_some() || !moving_joints(view, item).is_empty() {
            row["flexible"] = json!(item.flexible.is_some());
        }
        with_formulas(row, &item.expressions)
    });
    let joints = assembly
        .joints()
        .iter()
        .map(|joint| joint_state(joint, built));
    let links = assembly.motion_links().iter();
    let links = links.map(|link| link_state(link, built));
    let flexible = assembly.instances().iter();
    let positions = flexible
        .filter(|item| item.flexible.is_some())
        .flat_map(|item| {
            let moving = moving_joints(view, item).into_iter();
            moving.map(|joint| position_state(item, &joint, built, None))
        });
    let overrides = assembly.instances().iter().flat_map(|item| {
        item.overrides.iter().map(move |(parameter, value)| {
            json!({"override_of":item.id,"parameter":parameter,"expression":text(&value.text),
                "length_unit":value.units.length.suffix(),"angle_unit":value.units.angle.suffix()})
        })
    });
    let tool = ParameterTool::new(view, assembly, None);
    let parameters = assembly.parameters().iter();
    let parameters = parameters.map(|p| parameter_state(&tool, assembly, p));
    let patterns = assembly.patterns().iter();
    let patterns = patterns.map(|pattern| pattern_state(pattern, built));
    let copies = built.copies.iter().map(|copy| copy_state(copy, built));
    let inline = assembly.parts().iter();
    let inline = inline.map(|part| inline_state(part, assembly));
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
        .chain(parameters)
        .chain(patterns)
        .chain(copies)
        .chain(positions)
        .chain(inline)
        .skip(offset)
        .take(PAGE_SIZE + 1)
        .collect::<Vec<_>>();
    let next = (items.len() > PAGE_SIZE).then(|| offset + PAGE_SIZE);
    items.truncate(PAGE_SIZE);
    json!({"items":items,"next_offset":next,"solves_together":assembly.solves_together()})
}

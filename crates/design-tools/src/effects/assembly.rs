//! What the commands on an Assembly may write. A solve moves other placements
//! too, but never their sources, inputs or names.
use super::{id, primary, Allowed, Field, Item, Target, Value};
use assembly_module::assembly::Assembly;
use design_commands::assembly_edit::{Edit, SnapSide};
use project::ProjectView;
use uuid::Uuid;

const fn instance(field: Field, target: Target) -> Allowed {
    Allowed::edit(Item::Instance, field, target)
}

const fn joint(field: Field, target: Target) -> Allowed {
    Allowed::edit(Item::Joint, field, target)
}

/// A solve stores where it put the parts and at which motions the joints stand.
fn solved() -> Vec<Allowed> {
    vec![
        instance(Field::Placement, Target::Any),
        instance(Field::InnerPosition, Target::Any),
        joint(Field::Motion, Target::Any),
    ]
}

/// What a deleted joint held stays where it stood, without the formulas that
/// would move it.
fn left_standing() -> Vec<Allowed> {
    let cleared = Value::Flag(false);
    vec![
        instance(Field::PlacementNumbers, Target::Any),
        instance(Field::InnerPosition, Target::Any),
        instance(Field::Formula, Target::Any).value(cleared.clone()),
        joint(Field::Motion, Target::Any),
        joint(Field::Formula, Target::Any).value(cleared),
    ]
}

/// The joints that can lose a part when another one goes, because they hold a
/// copy a pattern makes.
fn on_copies(assembly: &Assembly) -> Target {
    let copy = |id: Uuid| assembly.instance(id).is_none();
    let joints = assembly.joints().iter().filter(|joint| {
        let snaps = [&joint.first, &joint.second].into_iter().flatten();
        snaps.map(|snap| snap.instance).any(copy)
    });
    Target::OneOf(joints.map(|joint| joint.id).collect())
}

/// `write` with what a solve moves.
fn and_solved(write: Allowed) -> Vec<Allowed> {
    let mut allowed = solved();
    allowed.push(write.once());
    allowed
}

fn exploded(view: &design_commands::sketch_edit::Target, field: Field) -> Option<Allowed> {
    Some(Allowed::edit(Item::ExplodedView, field, Target::Id(id(view)?)).once())
}

#[allow(clippy::too_many_lines, reason = "one arm per command")]
pub(super) fn effects(
    view: &ProjectView,
    assembly: &Assembly,
    edit: &Edit,
    seed: Uuid,
) -> Option<Vec<Allowed>> {
    let new = Target::Id(seed);
    // The commands store names without the spaces around them.
    let name = |name: &String| Value::Text(name.trim().to_owned());
    let own_joint = |target, field| Some(joint(field, Target::Id(id(target)?)));
    match edit {
        Edit::Insert {
            source_document, ..
        } => {
            let source = primary(view, id(source_document)?)?;
            let placed = Allowed::create(Item::Instance, new).value(Value::Source(source));
            Some(vec![placed.once()])
        }
        Edit::Move { instance: item, .. } => {
            let item = Target::Id(id(item)?);
            Some(vec![
                instance(Field::PlacementNumbers, item.clone()),
                instance(Field::Formula, item).value(Value::Flag(false)),
                // The parts jointed to it come along.
                instance(Field::Placement, Target::Any),
            ])
        }
        Edit::Ground {
            instance: item,
            grounded,
        } => {
            let item = Target::Id(id(item)?);
            Some(vec![
                instance(Field::Placement, item.clone()),
                instance(Field::Formula, item.clone()).value(Value::Flag(false)),
                instance(Field::Grounded, item)
                    .value(Value::Flag(*grounded))
                    .once(),
            ])
        }
        Edit::RenameInstance {
            instance: item,
            name: new,
        } => Some(vec![instance(Field::Name, Target::Id(id(item)?))
            .value(name(new))
            .once()]),
        Edit::SetOverride { instance: item, .. } | Edit::ResetOverride { instance: item, .. } => {
            Some(vec![
                instance(Field::Overrides, Target::Id(id(item)?)).once()
            ])
        }
        Edit::RemoveInstance { instance: item } => {
            let mut allowed = left_standing();
            allowed.extend([
                Allowed::remove(Item::Instance, Target::Id(id(item)?)).once(),
                Allowed::remove(Item::Joint, on_copies(assembly)),
            ]);
            Some(allowed)
        }
        Edit::CreateJoint { flip, .. } => Some(and_solved(
            Allowed::create(Item::Joint, new).value(Value::Flag(*flip)),
        )),
        Edit::RepickSnap {
            joint: item, side, ..
        } => Some(and_solved(own_joint(
            item,
            match side {
                SnapSide::First => Field::FirstSnap,
                SnapSide::Second => Field::SecondSnap,
            },
        )?)),
        Edit::RenameJoint {
            joint: item,
            name: new,
        } => Some(vec![own_joint(item, Field::Name)?.value(name(new)).once()]),
        Edit::ChangeJointKind { joint: item, .. } => {
            // A motion the new kind lacks loses its formula, and a name made
            // from the kind follows it.
            let mut allowed = and_solved(own_joint(item, Field::JointKind)?);
            allowed.extend([
                own_joint(item, Field::Formula)?.value(Value::Flag(false)),
                own_joint(item, Field::Name)?.once(),
            ]);
            Some(allowed)
        }
        Edit::SetAxis { joint: item, .. } => Some(and_solved(own_joint(item, Field::Axis)?)),
        Edit::FlipJoint { joint: item } => Some(and_solved(own_joint(item, Field::Flip)?)),
        Edit::SetLimit { joint: item, .. } | Edit::ClearLimit { joint: item, .. } => {
            Some(and_solved(own_joint(item, Field::Limits)?))
        }
        Edit::DriveJoint { .. } => Some(solved()),
        Edit::RemoveJoint { joint: item } => {
            let mut allowed = left_standing();
            allowed.push(Allowed::remove(Item::Joint, Target::Id(id(item)?)).once());
            Some(allowed)
        }
        Edit::SolveTogether { .. } => {
            let mut allowed = solved();
            allowed.push(joint(Field::Together, Target::Any).value(Value::Flag(true)));
            Some(allowed)
        }
        Edit::CreateLink { .. } => Some(and_solved(Allowed::create(Item::MotionLink, new))),
        Edit::RenameLink { link, name: new } => {
            let link = Target::Id(id(link)?);
            Some(vec![Allowed::edit(Item::MotionLink, Field::Name, link)
                .value(name(new))
                .once()])
        }
        Edit::ReverseLink { link } => Some(and_solved(Allowed::edit(
            Item::MotionLink,
            Field::LinkedMotion,
            Target::Id(id(link)?),
        ))),
        Edit::RemoveLink { link } => Some(vec![Allowed::remove(
            Item::MotionLink,
            Target::Id(id(link)?),
        )
        .once()]),
        Edit::CreateExplosion { name: new_name, .. } => {
            Some(vec![Allowed::create(Item::ExplodedView, new)
                .value(name(new_name))
                .once()])
        }
        // The whole list of steps is one field.
        Edit::AddStep { explosion, .. }
        | Edit::EditStep { explosion, .. }
        | Edit::RemoveStep { explosion, .. } => {
            Some(vec![exploded(explosion, Field::ExplodeSteps)?])
        }
        Edit::RenameExplosion {
            explosion,
            name: new,
        } => Some(vec![exploded(explosion, Field::Name)?.value(name(new))]),
        Edit::SetTrails { explosion, trails } => Some(vec![
            exploded(explosion, Field::Trails)?.value(Value::Flag(*trails))
        ]),
    }
}

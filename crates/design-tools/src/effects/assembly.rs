//! What the commands on an Assembly may write. A solve moves other placements
//! too, but never their sources, inputs or names.
use super::{id, primary, Allowed, Field, Item, Target, Value};
use assembly_module::{assembly::Assembly, tool::parameters::ParameterTool};
use design_commands::assembly_edit::{Edit, SnapSide};
use modeling_module::{
    expression::{names, Expression, Parameter},
    number::Input,
    persistent_data::ModelingTransaction,
    ModelingModule,
};
use project::{DataId, ProjectView};
use std::collections::BTreeSet;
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

/// The placements with an override reading the parameter `id`, which follows its name.
fn overrides_reading(view: &ProjectView, assembly: &Assembly, id: Uuid) -> Option<Target> {
    let parameter = assembly.parameters().iter().find(|p| p.id == id)?;
    let tool = ParameterTool::new(view, assembly, None);
    let reading = assembly.instances().iter().filter(|instance| {
        let mut set = instance.overrides.values();
        set.any(|e| reads(e, &parameter.name))
            && tool.overrides_read(instance.source, &parameter.name)
    });
    Some(Target::OneOf(reading.map(|i| i.id).collect()))
}

fn reads(expression: &Expression, name: &str) -> bool {
    names(&expression.text).iter().any(|read| read == name)
}

const fn new_text(parameter: Uuid) -> Allowed {
    Allowed::edit(
        Item::Parameter,
        Field::ParameterValue,
        Target::Id(parameter),
    )
    .once()
}

/// The parts modeled in the Assembly with a text that reads its parameter `name`, also one kept
/// from a deleted dimension, with one new text for each of these.
fn texts_reading<'a>(
    view: &'a ProjectView,
    assembly: &'a Assembly,
    name: &'a str,
) -> impl Iterator<Item = (DataId, Vec<Allowed>)> + 'a {
    let texts = move |part| {
        let data = view.open_data_by_id::<ModelingModule>(part)?.persistent;
        if data.parameters().iter().any(|p| p.name == name) {
            return None;
        }
        let parameters = data
            .parameters()
            .iter()
            .filter(|p| reads(&p.expression, name));
        let mut allowed: Vec<_> = parameters.map(|p| new_text(p.id)).collect();
        for step in data.steps() {
            let read = step
                .expressions
                .iter()
                .filter(|(_, text)| reads(text, name));
            allowed.extend(read.map(|(input, _)| {
                let of_step = |field| Allowed::edit(Item::Step, field, Target::Id(step.id));
                let text = match *input {
                    Input::Number(number) => of_step(Field::NumberFormula(number)),
                    Input::Dimension(id) => {
                        Allowed::edit(Item::Constraint, Field::Formula, Target::Id(id))
                            .within(step.id)
                    }
                    Input::SketchOffset | Input::SketchPattern { .. } | Input::TextHeight(_) => {
                        of_step(Field::InputFormula(*input))
                    }
                };
                text.value(Value::Flag(true)).once()
            }));
        }
        (!allowed.is_empty()).then_some((part, allowed))
    };
    let parts = assembly.parts().iter().map(|part| part.data);
    parts.filter_map(texts)
}

/// The parts modeled in the Assembly that `edit` reaches, with what it may write in each. A
/// renamed or deleted parameter changes the formulas reading it, and copies drawn in a sketch
/// follow a changed value.
pub(super) fn in_parts(
    view: &ProjectView,
    assembly: &Assembly,
    edit: &Edit,
) -> Vec<(DataId, Vec<Allowed>)> {
    let named = |target| {
        let id = id(target)?;
        let parameter = assembly.parameters().iter().find(|p| p.id == id)?;
        Some(parameter.name.clone())
    };
    let copies = |target| Allowed::edit(Item::Step, Field::Copies, target);
    // The sketches whose copies follow a parameter of this name.
    let following = |name: &str| {
        let mut parameters = assembly.parameters().clone();
        if parameters.iter().all(|p| p.name != name) {
            parameters.set(Parameter::new(name, "0"));
        }
        let read: Vec<_> = parameters.readers(name).into_iter().collect();
        let following = assembly.parts().iter().filter_map(|part| {
            let data = view.open_data_by_id::<ModelingModule>(part.data)?;
            let settled = data.persistent.settled_for_outer(&read);
            let steps: BTreeSet<_> = settled
                .iter()
                .filter_map(|tx| match tx {
                    ModelingTransaction::Edit { step_id, .. } => Some(*step_id),
                    _ => None,
                })
                .collect();
            let count = steps.len();
            let allowed = copies(Target::OneOf(steps)).most(count);
            (count > 0).then(|| (part.data, vec![allowed]))
        });
        following.collect()
    };
    match edit {
        Edit::AddParameter { name, .. } => following(name),
        Edit::EditParameter { parameter, .. } => {
            named(parameter).map_or_else(Vec::new, |name| following(&name))
        }
        Edit::RenameParameter { parameter, .. } => named(parameter).map_or_else(Vec::new, |old| {
            texts_reading(view, assembly, &old).collect()
        }),
        // The sketches settle on the value put in its place.
        Edit::RemoveParameter { parameter } => named(parameter).map_or_else(Vec::new, |old| {
            texts_reading(view, assembly, &old)
                .map(|(part, mut texts)| {
                    texts.push(copies(Target::Any));
                    (part, texts)
                })
                .collect()
        }),
        _ => Vec::new(),
    }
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
        Edit::AddParameter { name: new_name, .. } => {
            Some(vec![Allowed::create(Item::Parameter, new)
                .value(Value::Text(new_name.clone()))
                .once()])
        }
        Edit::EditParameter { parameter, .. } => Some(vec![Allowed::edit(
            Item::Parameter,
            Field::ParameterValue,
            Target::Id(id(parameter)?),
        )
        .once()]),
        Edit::RenameParameter {
            parameter,
            name: new,
        } => {
            let parameter = id(parameter)?;
            Some(vec![
                Allowed::edit(Item::Parameter, Field::Name, Target::Id(parameter))
                    .value(Value::Text(new.clone()))
                    .once(),
                instance(
                    Field::Overrides,
                    overrides_reading(view, assembly, parameter)?,
                ),
            ])
        }
        Edit::RemoveParameter { parameter } => {
            let parameter = id(parameter)?;
            let parameters = assembly.parameters();
            let gone = parameters.iter().find(|p| p.id == parameter)?;
            // Its value goes into the parameters reading it, a new text for each.
            let reading = parameters
                .iter()
                .filter(|p| reads(&p.expression, &gone.name));
            let mut allowed: Vec<_> = reading.map(|p| new_text(p.id)).collect();
            allowed.extend([
                Allowed::remove(Item::Parameter, Target::Id(parameter)).once(),
                instance(
                    Field::Overrides,
                    overrides_reading(view, assembly, parameter)?,
                ),
            ]);
            Some(allowed)
        }
        Edit::SetExpression { item, .. } => {
            let item = id(item)?;
            let formula = Value::Flag(true);
            if assembly.joint(item).is_some() {
                let formula = joint(Field::Formula, Target::Id(item)).value(formula);
                return Some(and_solved(formula));
            }
            let item = Target::Id(item);
            Some(vec![
                instance(Field::PlacementNumbers, item.clone()),
                instance(Field::Formula, item).value(formula).once(),
                // The parts jointed to it come along.
                instance(Field::Placement, Target::Any),
            ])
        }
        Edit::ClearExpression { item, .. } => {
            let item = id(item)?;
            let cleared = if assembly.joint(item).is_some() {
                joint(Field::Formula, Target::Id(item))
            } else {
                instance(Field::Formula, Target::Id(item))
            };
            Some(vec![cleared.value(Value::Flag(false)).once()])
        }
    }
}

//! New features whose inputs are steps of the current Part.
use super::{
    create_feature, id, input, mode, problem, profile, step, wire, BuiltModel, Edit, Error,
    ModelingOperation, PersistentData, Target, Tx,
};
use modeling_module::{
    body::{Body, BodyId},
    operation::{
        combine::{Combine, CombineMode},
        extrude::ExtrudeMode,
        loft::Loft,
        move_body::{default_pivot, MoveBody},
        scale::{Scale, ScaleCenter},
    },
    placement::Placement,
    profile::build_profile,
    tool::{combine, kind::Kind, loft, move_body, scale},
};
use texts::untranslated;
use uuid::Uuid;

// The creator is public. The complete body ID, including its topology seed,
// comes only from this build. Never choose by position or guess a split piece.
pub(super) fn current_body<'a>(
    part: &PersistentData,
    model: &'a BuiltModel,
    target: &Target,
) -> Result<&'a Body, Error> {
    let creator = step(part, id(target)?)?;
    if creator.suppressed {
        return Err(Error::Stale);
    }
    let mut matches = model.bodies.iter().filter(|b| b.id.step == creator.id);
    let found = matches.next().ok_or(Error::Stale)?;
    if matches.next().is_some() || model.piece_mark(&found.id).is_some() {
        return Err(problem(untranslated(
            "Pick a step that identifies one whole body in this Part.",
        )));
    }
    Ok(found)
}

/// The body an edit of the body itself is about.
pub(super) fn built_body<'a>(
    part: &PersistentData,
    model: &'a BuiltModel,
    target: &Target,
) -> Result<&'a Body, Error> {
    // A partial build can make an ambiguous body look unique.
    if !model.errors.is_empty() {
        return Err(problem(untranslated("A step of this Part fails, so its bodies are not certain. Find it with the geometry query diagnostics and repair it first.")));
    }
    current_body(part, model, target)
}

pub(super) fn body(
    part: &PersistentData,
    model: &BuiltModel,
    target: &Target,
) -> Result<BodyId, Error> {
    Ok(current_body(part, model, target)?.id.clone())
}

// The model subtracts all tools at once. A successful cut by one tool can
// otherwise consume a second tool that only grazes or misses the target.
pub(super) fn check_cutter(target: &Body, tool: &Body) -> Result<(), Error> {
    // A boolean can write into both operands. Other threads use this model.
    let target = target.shape.deep_copy().map_err(|_| Error::Failed)?;
    let tool = tool.shape.deep_copy().map_err(|_| Error::Failed)?;
    let common = target.intersect(&tool).map_err(|_| Error::Failed)?;
    let volume = common.volume();
    // Use the same volume tolerance (mm³) as Combine in the model.
    if !volume.is_finite() || volume <= 1e-9 {
        return Err(problem(untranslated(
            "Each cutting body must overlap the target before it can be consumed.",
        )));
    }
    Ok(())
}

fn combine(
    model: &BuiltModel,
    target: &Body,
    tools: &[&Body],
    mode: wire::CombineMode,
    keep_tools: bool,
) -> Result<Combine, Error> {
    if mode == wire::CombineMode::Subtract && !keep_tools {
        for tool in tools {
            check_cutter(target, tool)?;
        }
    }
    let mut combine = Combine {
        mode: match mode {
            wire::CombineMode::Add => CombineMode::Join,
            wire::CombineMode::Subtract => CombineMode::Cut,
            wire::CombineMode::Intersect => CombineMode::Intersect,
        },
        keep_tools,
        ..Combine::default()
    };
    combine::take_target(&mut combine, target.id.clone(), model);
    combine.tools = tools.iter().map(|tool| tool.id.clone()).collect();
    Ok(combine)
}

fn section(part: &PersistentData, model: &BuiltModel, target: &Target) -> Result<Uuid, Error> {
    let (id, sketch) = profile(part, model, target)?;
    // Like a Loft in the model, count the resolved curve regions, excluding text.
    let outline = build_profile(*id, sketch);
    if outline.too_large {
        return Err(Error::TooLarge);
    }
    if outline.regions.len() != 1 {
        return Err(problem(untranslated(
            "Each Loft sketch must have one closed region.",
        )));
    }
    Ok(*id)
}

pub(super) fn create(
    part: &PersistentData,
    model: &BuiltModel,
    edit: &Edit,
    seed: Uuid,
) -> Result<Vec<Tx>, Error> {
    // A partial build can make an ambiguous body look unique.
    if !model.errors.is_empty()
        || !model.occurrences.is_empty()
        || model.preview.is_some()
        || model.unpreviewed_bodies.is_some()
    {
        return Err(Error::Failed);
    }
    let (name, operation) = match edit {
        Edit::Loft {
            name,
            sections,
            mode: choice,
        } => {
            let mode = mode(*choice);
            if mode == ExtrudeMode::Subtract && model.bodies.is_empty() {
                return Err(input(untranslated(
                    "There is no body to cut yet. Use mode add or new_body.",
                )));
            }
            let sections = sections.iter().map(|t| section(part, model, t));
            let sections = sections.collect::<Result<Vec<_>, _>>()?;
            let mut loft = Loft::new();
            loft.set_mode(mode, mode == ExtrudeMode::NewBody);
            loft::take_sections(&mut loft, &sections, Vec::new());
            (name, ModelingOperation::Loft(loft))
        }
        Edit::Combine {
            name,
            target_step,
            tool_steps,
            mode,
            keep_tools,
        } => {
            let target = current_body(part, model, target_step)?;
            let tools = tool_steps
                .iter()
                .map(|t| current_body(part, model, t))
                .collect::<Result<Vec<_>, _>>()?;
            let combine = combine(model, target, &tools, *mode, *keep_tools)?;
            (name, ModelingOperation::Combine(combine))
        }
        Edit::Move {
            name,
            body_step,
            translation_mm,
        } => {
            let selected = current_body(part, model, body_step)?;
            // A later rotation edit turns about the body's center before translation.
            if !default_pivot(&selected.shape)
                .is_some_and(|center| center.iter().all(|n| n.is_finite()))
            {
                return Err(Error::Failed);
            }
            let mut movement = MoveBody {
                placement: Placement {
                    translation: *translation_mm,
                    ..Placement::default()
                },
                ..MoveBody::default()
            };
            move_body::take_body(&mut movement, selected);
            (name, ModelingOperation::Move(movement))
        }
        Edit::Scale {
            name,
            body_steps,
            center,
            factor,
        } => {
            let bodies = body_steps.iter().map(|t| body(part, model, t));
            let mut scale = Scale {
                bodies: bodies.collect::<Result<_, _>>()?,
                factor: *factor,
                ..Scale::default()
            };
            let center = match center {
                wire::ScaleCenter::Bodies => ScaleCenter::Bodies,
                wire::ScaleCenter::Origin => ScaleCenter::Origin,
            };
            scale::set_center(&mut scale, &center);
            (name, ModelingOperation::Scale(scale))
        }
        _ => return Err(Error::Invalid),
    };
    create_feature(part, seed, name, operation)
}

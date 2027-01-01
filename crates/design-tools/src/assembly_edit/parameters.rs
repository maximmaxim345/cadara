//! The parameters of an Assembly and the formulas its numbers read them with. An edit of a
//! parameter also reaches the parts modeled in the Assembly, in their own data.
use super::{
    problem, target, Assembly, DataId, Dialog, DraftItem, Edit, Error, Split, Target, Tx, Uuid,
};
use crate::input;
use crate::part_edit::{check_budget, check_values, needs_placement_check};
use crate::wire::assembly_edit::{NumberField, MAX_PATTERN_COUNT};
use assembly_module::{
    assembly::{Instance, InstanceChange},
    freedom::Freedom,
    joint::{Joint, JointChange},
    number::{Number, Numbered},
    pattern::{InstancePattern, InstancePatternChange},
    tool::{
        host::{HostWrite, HostWrites},
        joint::edit_joint,
        numbers::{moved_instance, tilt_refusal, with_joint_value},
        parameters::{ParameterTool, RenameRefusal, Stays},
        pattern::edit_pattern,
        ItemTool,
    },
};
use design_commands::quoted;
use modeling_module::{
    expression::{parameter_literal, valid_name, Expression, Parameter, Units},
    inputs::ProjectInputs,
    persistent_data::{ModelingTransaction, PersistentData, TypedNote},
    ModelingModule,
};
use module::{tool::Write, DataSection};
use project::ProjectView;
use serde_json::{json, Value};
use texts::untranslated;

/// The number of a placement or a joint that `field` names.
#[must_use]
pub const fn number_of(field: NumberField) -> Number {
    match field {
        NumberField::XMm => Number::Position(0),
        NumberField::YMm => Number::Position(1),
        NumberField::ZMm => Number::Position(2),
        NumberField::RotateXDeg => Number::Rotation(0),
        NumberField::RotateYDeg => Number::Rotation(1),
        NumberField::RotateZDeg => Number::Rotation(2),
        NumberField::AngleDeg => Number::Angle,
        NumberField::OffsetMm => Number::Offset,
        NumberField::FirstAcrossMm => Number::Across(0),
        NumberField::SecondAcrossMm => Number::Across(1),
        NumberField::TiltDeg => Number::Tilt,
        NumberField::DirectionDeg => Number::Direction,
        NumberField::Count => Number::Count,
        NumberField::SpacingMm => Number::Spacing,
    }
}

/// The field a command names `number` of a placement or a joint by.
#[must_use]
pub const fn field_of(number: Number) -> NumberField {
    match number {
        Number::Position(0) => NumberField::XMm,
        Number::Position(1) => NumberField::YMm,
        Number::Position(_) => NumberField::ZMm,
        Number::Rotation(0) => NumberField::RotateXDeg,
        Number::Rotation(1) => NumberField::RotateYDeg,
        Number::Rotation(_) => NumberField::RotateZDeg,
        Number::Angle => NumberField::AngleDeg,
        Number::Offset => NumberField::OffsetMm,
        Number::Across(0) => NumberField::FirstAcrossMm,
        Number::Across(_) => NumberField::SecondAcrossMm,
        Number::Tilt => NumberField::TiltDeg,
        Number::Direction => NumberField::DirectionDeg,
        Number::Count => NumberField::Count,
        Number::Spacing => NumberField::SpacingMm,
    }
}

/// The changes of `writes` to saved data, in their order in each data.
fn split(writes: &HostWrites) -> Split {
    let mut split = Split::default();
    for write in writes {
        match write {
            HostWrite::Assembly(Write::Persistent(tx)) => split.0.push(tx.clone()),
            HostWrite::Part(part, Write::Persistent(tx)) => split.1.push((*part, tx.clone())),
            // A command runs on saved data, where no dialog is open.
            HostWrite::Assembly(Write::Session(_)) | HostWrite::Part(_, Write::Session(_)) => {}
        }
    }
    split
}

fn found<'a>(assembly: &'a Assembly, wanted: &Target) -> Result<&'a Parameter, Error> {
    let wanted = target(wanted)?;
    let mut matching = assembly.parameters().iter().filter(|p| p.id == wanted);
    let parameter = matching.next().ok_or(Error::Stale)?;
    if matching.next().is_some() {
        return Err(Error::Invalid);
    }
    Ok(parameter)
}

/// `parameter` with the typed `text`, as the formulas reading it take it.
fn typed(tool: &ParameterTool<'_>, parameter: Parameter, text: &str) -> Result<Parameter, Error> {
    let typed = Parameter {
        expression: Expression::new(text.trim(), Units::default()),
        ..parameter
    };
    let fitted = tool.fitted(&typed);
    if matches!(fitted.note, Some(TypedNote::ReadAs { .. })) {
        return Err(problem(untranslated(
            "A formula may read this parameter in different units. Specify the length or angle unit explicitly.",
        )));
    }
    Ok(Parameter {
        expression: fitted.expression,
        ..typed
    })
}

/// What a command on a parameter writes, by the tool of the Parameters panel alone. `None` for
/// the other commands.
///
/// # Errors
/// Rejects a missing parameter, a name or a value it can't have, and one without a value that
/// could take its place.
fn parameter_writes(
    view: &ProjectView,
    assembly: &Assembly,
    edit: &Edit,
    seed: Uuid,
) -> Result<Option<(Uuid, Split)>, Error> {
    let tool = ParameterTool::new(view, assembly, None);
    let parameters = assembly.parameters();
    let available = |name: &str| {
        if !valid_name(name) {
            return Err(problem(untranslated(
                "A parameter name starts with a letter, holds only letters, digits and underscores and is no unit like mm. Choose another name.",
            )));
        }
        if parameters.iter().any(|p| p.name == name) {
            return Err(problem(untranslated(
                "The Assembly already has a parameter of this name. Choose another name.",
            )));
        }
        Ok(())
    };
    let refused = |refusal: RenameRefusal| {
        match refusal {
        RenameRefusal::TooLong(_) => Error::TooLarge,
        RenameRefusal::PartsOwn { .. } => problem(untranslated(
            "A part modeled in this Assembly reads this parameter and has one of the new name itself. Choose another name.",
        )),
    }
    };
    let (id, writes) = match edit {
        Edit::AddParameter { name, expression } => {
            available(name)?;
            if seed.is_nil() || parameters.iter().any(|p| p.id == seed) {
                return Err(Error::Invalid);
            }
            let new = Parameter {
                id: seed,
                ..Parameter::new(name.clone(), "")
            };
            let new = typed(&tool, new, expression)?;
            (seed, tool.save(Some(new), None).map_err(refused)?)
        }
        Edit::EditParameter {
            parameter,
            expression,
        } => {
            let old = found(assembly, parameter)?;
            let set = typed(&tool, old.clone(), expression)?;
            (old.id, tool.save(Some(set), None).map_err(refused)?)
        }
        Edit::RenameParameter { parameter, name } => {
            let old = found(assembly, parameter)?;
            available(name)?;
            let renamed = Some((old.name.clone(), name.clone()));
            (old.id, tool.save(None, renamed).map_err(refused)?)
        }
        Edit::RemoveParameter { parameter } => {
            let old = found(assembly, parameter)?;
            parameter_literal(&old.name, parameters).ok_or_else(|| input(untranslated("This parameter has no value to leave in the formulas that use it. Fix it with edit_parameter first.")))?;
            let writes = tool.delete(&old.name).map_err(|stays| match stays {
                Stays::TooLong(_) => Error::TooLarge,
                Stays::Unsolved { part, .. } => Error::Design(format!(
                    "{} {} {}",
                    untranslated("A sketch in"),
                    quoted(&part),
                    untranslated("reads this parameter and its sizes contradict each other. Ask the user to fix that sketch, or keep the parameter."),
                )),
            })?;
            (old.id, writes)
        }
        _ => return Ok(None),
    };
    Ok(Some((id, split(&writes))))
}

/// `part` with the parameters around it as its own, so it can be compared with another host.
#[must_use]
pub fn hosted(part: &PersistentData, outer: &[Parameter]) -> PersistentData {
    let mut hosted = part.clone();
    for parameter in outer {
        if part.parameters().iter().all(|p| p.name != parameter.name) {
            hosted.apply(ModelingTransaction::SetParameter(parameter.clone()));
        }
    }
    hosted
}

/// Check the parts modeled in the Assembly `before` at every value its placements set, before
/// anything rebuilds with the parameters of `after`.
///
/// `part` gives each one as it is and as it will be, and `files` those they import.
///
/// # Errors
/// Returns the first pattern or profile budget failure.
pub fn check_inline_budget(
    before: &Assembly,
    after: &Assembly,
    files: &dyn ProjectInputs,
    part: impl Fn(DataId) -> Option<[PersistentData; 2]>,
) -> Result<(), Error> {
    let [old_scope, new_scope] = [before, after].map(|a| a.parameters().as_outer());
    for inline in before.parts() {
        let Some([old, new]) = part(inline.data) else {
            continue;
        };
        let mut steps = old.steps().iter().chain(new.steps());
        if !steps.any(|s| !s.suppressed && needs_placement_check(&s.operation)) {
            continue;
        }
        let both = [hosted(&old, &old_scope), hosted(&new, &new_scope)];
        check_budget(&both[0], &both[1], files)?;
        for item in after.instances().iter().filter(|i| i.source == inline.data) {
            let previous = before.instance(item.id).map(|i| &i.overrides);
            if item.overrides.is_empty()
                && previous.is_none_or(std::collections::BTreeMap::is_empty)
            {
                continue;
            }
            let previous = old.overridden(previous.unwrap_or(&item.overrides));
            let next = new.overridden(&item.overrides);
            let both = [hosted(&previous, &old_scope), hosted(&next, &new_scope)];
            check_budget(&both[0], &both[1], files)?;
        }
    }
    Ok(())
}

/// Holds a count that a changed parameter raises to what a command may set itself.
fn check_counts(before: &Assembly, after: &Assembly) -> Result<(), Error> {
    let count = |assembly: &Assembly, pattern: Uuid| {
        let formula = assembly.pattern(pattern)?.expressions.get(Number::Count)?;
        let value = formula.evaluate(Number::Count.unit(), assembly.parameters());
        value.ok()
    };
    let too_many = after.patterns().iter().any(|pattern| {
        count(after, pattern.id).is_some_and(|now| {
            now > f64::from(MAX_PATTERN_COUNT)
                && count(before, pattern.id).is_none_or(|was| now > was)
        })
    });
    if too_many {
        return Err(problem(untranslated(
            "A pattern reads this parameter for its count and would get more than 100 places. Choose a smaller value.",
        )));
    }
    Ok(())
}

/// The part modeled in an Assembly as it is in `view` and after its `writes`.
#[must_use]
pub fn inline_part(
    view: &ProjectView,
    data: DataId,
    writes: &[(DataId, ModelingTransaction)],
) -> Option<[PersistentData; 2]> {
    let old = view.open_data_by_id::<ModelingModule>(data)?.persistent;
    let mut new = old.clone();
    for (_, tx) in writes.iter().filter(|(id, _)| *id == data) {
        new.apply(tx.clone());
    }
    Some([old.clone(), new])
}

impl Dialog<'_> {
    pub(super) fn change_parameter(
        &mut self,
        view: &ProjectView,
        data: DataId,
        edit: &Edit,
        seed: Uuid,
    ) -> Result<(Uuid, Vec<Tx>), Error> {
        let (id, (writes, parts)) =
            parameter_writes(view, self.assembly, edit, seed)?.ok_or(Error::Invalid)?;
        // The grant covers the document of the Assembly. Parts modeled in it live there.
        let owner = view.owner_of(data);
        if parts.iter().any(|(part, _)| view.owner_of(*part) != owner) {
            return Err(problem(untranslated(
                "This parameter reaches a part in another document. Edit it in the app.",
            )));
        }
        let mut next = self.assembly.clone();
        for tx in &writes {
            next.apply(tx.clone());
        }
        let after = next.parameters();
        check_values(self.assembly.parameters(), after, after, id)?;
        check_counts(self.assembly, &next)?;
        check_inline_budget(self.assembly, &next, view, |data| {
            inline_part(view, data, &parts)
        })?;
        self.parts = parts;
        Ok((id, writes))
    }

    /// Gives a number the formula `text`, or leaves it at its value without one.
    pub(super) fn change_expression(
        &mut self,
        item: &Target,
        field: NumberField,
        text: Option<&str>,
    ) -> Result<(Uuid, Vec<Tx>), Error> {
        let id = target(item)?;
        let number = number_of(field);
        if self.assembly.joint(id).is_some() {
            let id = self.joint_id(item)?;
            let joint = self.assembly.joint(id).ok_or(Error::Stale)?;
            return self.with_formula(joint, id, number, text);
        }
        if self.assembly.pattern(id).is_some() {
            let mut same = self.assembly.patterns().iter().filter(|p| p.id == id);
            let pattern = same.next().ok_or(Error::Stale)?;
            if same.next().is_some() {
                return Err(Error::Invalid);
            }
            return self.with_formula(pattern, id, number, text);
        }
        let id = self.instance(item)?.id;
        let instance = self.assembly.instance(id).ok_or(Error::Stale)?;
        self.with_formula(instance, id, number, text)
    }

    fn with_formula<I: Formulated>(
        &mut self,
        item: &I,
        id: Uuid,
        number: Number,
        text: Option<&str>,
    ) -> Result<(Uuid, Vec<Tx>), Error> {
        if text.is_none() && item.expressions().get(number).is_some() {
            return Ok((id, vec![item.typed(number, None)]));
        }
        if item.value(number).is_none() || text.is_some() && !item.moves(number) {
            let held = NumberField::ALL.into_iter().filter(|field| {
                let number = number_of(*field);
                item.value(number).is_some() && item.moves(number)
            });
            let held: Vec<_> = held.map(|field| json!(field)).collect();
            let why = untranslated("The item has no such number.");
            return Err(Error::Design(if held.is_empty() {
                format!("{why} {}", untranslated("It has none a formula can set."))
            } else {
                let these = untranslated("It has these:");
                let held: Vec<_> = held.iter().filter_map(Value::as_str).collect();
                format!("{why} {these} {}.", held.join(", "))
            }));
        }
        let Some(text) = text else {
            return Err(Error::Unchanged(untranslated(
                "This number has no formula.",
            )));
        };
        if !item.free(self) {
            return Err(problem(untranslated(
                "A formula needs a free root placement. Unground it or set the number of its joint.",
            )));
        }
        let formula = Expression::new(text.trim(), Units::default());
        if formula.is_plain() {
            return Err(problem(untranslated(
                "This formula reads no parameter. Set the number itself instead.",
            )));
        }
        let value = formula
            .evaluate(number.unit(), self.assembly.parameters())
            .map_err(|_| {
                problem(untranslated(
                    "Check the formula's units, parameter names and circular references.",
                ))
            })?;
        let mut moved = item.clone();
        moved.set_value(number, value);
        let held = moved.value(number).is_some_and(|at| {
            // Limits hold a joint, which would then not be where its formula says.
            (at - value).abs() <= 1e-9 * value.abs().max(1.)
        });
        if !held || number.unit().size_refusal(value).is_some() || item.refuses(number, value) {
            return Err(problem(untranslated(
                "The value of this formula is outside the limits of the number.",
            )));
        }
        let mut edits = item.set(number, value);
        edits.push(item.typed(number, Some(formula)));
        self.session(ItemTool::open(item.draft(), false, false));
        self.edit(edits);
        Ok((id, Vec::new()))
    }
}

/// A placement, a joint or a pattern, whose numbers can have a formula.
trait Formulated: Numbered {
    fn draft(&self) -> DraftItem;
    /// Whether the number moves it, which that of a locked joint does not.
    fn moves(&self, number: Number) -> bool;
    fn free(&self, dialog: &Dialog<'_>) -> bool;
    fn refuses(&self, number: Number, value: f64) -> bool;
    fn set(&self, number: Number, value: f64) -> Vec<Tx>;
    fn typed(&self, number: Number, formula: Option<Expression>) -> Tx;
}

impl Formulated for Instance {
    fn draft(&self) -> DraftItem {
        DraftItem::Instance(self.clone())
    }

    fn moves(&self, _: Number) -> bool {
        true
    }

    fn free(&self, dialog: &Dialog<'_>) -> bool {
        dialog.built.freedom(self.id) == (Freedom::Free { root: self.id })
    }

    fn refuses(&self, _: Number, _: f64) -> bool {
        false
    }

    fn set(&self, number: Number, value: f64) -> Vec<Tx> {
        let mut to = self.clone();
        to.set_value(number, value);
        moved_instance(self, to.placement)
    }

    fn typed(&self, number: Number, formula: Option<Expression>) -> Tx {
        Tx::EditInstance {
            id: self.id,
            change: InstanceChange::SetExpression(number, formula),
        }
    }
}

impl Formulated for Joint {
    fn draft(&self) -> DraftItem {
        DraftItem::Joint(self.clone())
    }

    fn moves(&self, number: Number) -> bool {
        self.kind.leaves(number)
    }

    fn free(&self, _: &Dialog<'_>) -> bool {
        true
    }

    fn refuses(&self, number: Number, value: f64) -> bool {
        number == Number::Tilt && tilt_refusal(value).is_some()
    }

    fn set(&self, number: Number, value: f64) -> Vec<Tx> {
        with_joint_value(self, number, value)
    }

    fn typed(&self, number: Number, formula: Option<Expression>) -> Tx {
        edit_joint(self, JointChange::SetExpression(number, formula))
    }
}

impl Formulated for InstancePattern {
    fn draft(&self) -> DraftItem {
        DraftItem::Pattern(self.clone())
    }

    fn moves(&self, _: Number) -> bool {
        true
    }

    fn free(&self, _: &Dialog<'_>) -> bool {
        true
    }

    fn refuses(&self, number: Number, value: f64) -> bool {
        self.refusal(number, value).is_some()
            || number == Number::Count && value > f64::from(MAX_PATTERN_COUNT)
    }

    // The formula alone, which the assembly evaluates when it stores it.
    fn set(&self, _: Number, _: f64) -> Vec<Tx> {
        Vec::new()
    }

    fn typed(&self, number: Number, formula: Option<Expression>) -> Tx {
        edit_pattern(self, InstancePatternChange::SetExpression(number, formula))
    }
}

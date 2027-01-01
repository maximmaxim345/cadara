//! An exploded view adds translations to solved placements. It never writes
//! the placements themselves or changes which view a tab shows.
use super::{
    input, persistent, problem, report::failed_placement, target, Assembly, AssemblySession,
    BuiltAssembly, Dialog, DraftItem, Edit, Error, ItemId, ItemTool, ProjectView, Target, Tx,
};
use assembly_module::{
    explosion::{Along, ExplodeStep, Explosion, Places},
    tool::explode::StepMove,
};
use design_commands::{
    assembly_edit::{
        explosion_motion, explosion_steps, first_explosion_step, MAX_EXPLOSION_REFERENCES,
        MAX_EXPLOSION_STEPS, MAX_STEP_INSTANCES,
    },
    valid_distance_mm, Limit,
};
use modeling_module::persistent_data::BuiltModel;
use std::collections::BTreeSet;
use texts::untranslated;
use uuid::Uuid;

/// Check a stored exploded view against the model of its source assembly.
/// A drawing may show desktop steps that follow a part or space parts evenly.
///
/// # Errors
/// Rejects oversized or ambiguous step lists, missing parts (even when only
/// one of several parts is gone), lost directions and unusable distances.
pub fn validate_explosion(explosion: &Explosion, model: &BuiltModel) -> Result<(), Error> {
    checked_parts(explosion, model).map(drop)
}

fn checked_parts(explosion: &Explosion, model: &BuiltModel) -> Result<BTreeSet<Uuid>, Error> {
    let steps = explosion.steps.len();
    if steps > MAX_EXPLOSION_STEPS {
        let what = untranslated("Steps of one exploded view");
        return Err(Limit::new(what, MAX_EXPLOSION_STEPS as u64, steps as u64).into());
    }
    if explosion.id.is_nil() || explosion.steps.is_empty() {
        return Err(Error::Invalid);
    }
    let mut ids = BTreeSet::from([explosion.id]);
    let mut parts = BTreeSet::new();
    let mut count = 0;
    for step in &explosion.steps {
        let moved = step.instances.len();
        if moved > MAX_STEP_INSTANCES {
            let what = untranslated("Placements one step of an exploded view moves");
            return Err(Limit::new(what, MAX_STEP_INSTANCES as u64, moved as u64).into());
        }
        count += step.instances.len();
        if count > MAX_EXPLOSION_REFERENCES {
            let what = untranslated("Placements all steps of an exploded view move");
            return Err(Limit::over(what, MAX_EXPLOSION_REFERENCES as u64).into());
        }
        if step.id.is_nil()
            || !ids.insert(step.id)
            || step.instances.is_empty()
            || !valid_distance_mm(step.distance.abs())
        {
            return Err(Error::Invalid);
        }
        parts.extend(step.instances.iter().copied());
        parts.extend(step.along.of);
    }
    if parts.contains(&Uuid::nil()) || !ids.is_disjoint(&parts) {
        return Err(Error::Invalid);
    }
    let mut places = Places::new();
    for item in &model.occurrences {
        if parts.contains(&item.id) && places.insert(item.id, item.placement).is_some() {
            return Err(Error::Invalid);
        }
    }
    if places.len() != parts.len() {
        return Err(Error::Stale);
    }
    if explosion.steps.iter().any(|step| {
        step.shift(&places)
            .is_none_or(|shift| !shift.norm().is_normal())
    }) {
        return Err(input(untranslated("A step of the exploded view has no direction, or its distance does not move the parts.")));
    }
    Ok(parts)
}

/// `explosion` under the ID `seed`, with the step IDs that follow from it.
fn numbered(mut explosion: Explosion, seed: Uuid) -> Explosion {
    explosion.id = seed;
    for (step, id) in explosion.steps.iter_mut().zip(explosion_steps(seed)) {
        step.id = id;
    }
    explosion
}

/// A new exploded view with the steps the Explode dialog suggests, which take the assembly apart.
/// It has none where there is nothing to take apart.
#[must_use]
pub fn suggested_explosion(
    assembly: &Assembly,
    built: &BuiltAssembly,
    name: &str,
    seed: Uuid,
) -> Explosion {
    let session = AssemblySession::default();
    let explosion = Explosion {
        id: seed,
        name: name.trim().to_owned(),
        steps: ItemTool::new(assembly, &session).suggested_steps(built),
        trails: true,
    };
    numbered(explosion, seed)
}

/// A copy of the exploded view `id` under the next free name, with IDs that follow from `seed`.
#[must_use]
pub fn duplicated_explosion(assembly: &Assembly, id: Uuid, seed: Uuid) -> Option<Explosion> {
    let session = AssemblySession::default();
    let writes = persistent(ItemTool::new(assembly, &session).duplicate_explosion(id));
    writes.into_iter().find_map(|write| match write {
        Tx::AddExplosion(copy) => Some(numbered(copy, seed)),
        _ => None,
    })
}

impl Dialog<'_> {
    fn require_complete_placement(&self, part: Uuid) -> Result<(), Error> {
        if failed_placement(self.built, self.failures, part) {
            return Err(problem(untranslated(
                "An exploded view cannot include an incomplete placement. Inspect its source.",
            )));
        }
        Ok(())
    }

    fn explosion_step(
        &self,
        id: Uuid,
        instances: &[Target],
        translation_mm: [f64; 3],
    ) -> Result<ExplodeStep, Error> {
        let (direction, distance) = explosion_motion(translation_mm).ok_or_else(|| {
            input(untranslated(
                "translation_mm of an exploded view takes a shift of more than 0 mm.",
            ))
        })?;
        let mut parts = BTreeSet::new();
        for item in instances {
            let part = self.instance(item)?.id;
            self.require_complete_placement(part)?;
            if !parts.insert(part) {
                return Err(input(untranslated(
                    "instances names the same placement twice.",
                )));
            }
        }
        Ok(ExplodeStep {
            id,
            instances: parts,
            along: Along::of_assembly(direction),
            distance,
            evenly: false,
        })
    }

    fn check_steps(&self, explosion: &Explosion) -> Result<(), Error> {
        for step in &explosion.steps {
            self.check_new(step.id)?;
        }
        // A saved assembly names its placements and the copies of a count, not those of holes.
        let patterns = self.assembly.patterns().iter();
        let copies = patterns.filter_map(|pattern| self.assembly.copies_of(pattern.id));
        let copies: BTreeSet<Uuid> = copies.flatten().collect();
        let named = |id: &Uuid| self.assembly.instance(*id).is_some() || copies.contains(id);
        let mut steps = explosion.steps.iter();
        if steps.all(|step| step.instances.iter().chain(&step.along.of).all(named)) {
            return Ok(());
        }
        Err(problem(untranslated(
            "A step would move a copy that fills a hole. Edit this exploded view in the Explode dialog.",
        )))
    }

    fn new_explosion(
        &mut self,
        id: Uuid,
        name: &str,
        instances: &[Target],
        translation_mm: [f64; 3],
    ) -> Result<(), Error> {
        self.check_new(id)?;
        let first = first_explosion_step(id);
        self.check_new(first)?;
        if self.built.model.occurrences.len() < 2 {
            return Err(problem(untranslated(
                "Place at least two parts before creating an exploded view.",
            )));
        }
        let explosion = Explosion {
            id,
            name: name.trim().to_owned(),
            steps: vec![self.explosion_step(first, instances, translation_mm)?],
            trails: true,
        };
        self.session(ItemTool::open(DraftItem::Explosion(explosion), true, false));
        Ok(())
    }

    fn replace_step(
        &mut self,
        id: Uuid,
        instances: &[Target],
        translation_mm: [f64; 3],
    ) -> Result<Uuid, Error> {
        self.session(self.tool().show_step(id));
        // The dialog falls back to the last step if its selection disappeared.
        // A command must never replace a different step.
        let open = self
            .tool()
            .open_step()
            .filter(|s| s.id == id)
            .ok_or(Error::Stale)?;
        if open.along.of.is_some() || open.evenly {
            return Err(problem(untranslated(
                "This step follows a part or spaces parts evenly. Edit it in the Explode dialog.",
            )));
        }
        let next = self.explosion_step(id, instances, translation_mm)?;
        self.edit(self.tool().edit_step(|step| *step = next));
        Ok(id)
    }

    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    pub(super) fn prepare_explosion(
        &mut self,
        view: &ProjectView,
        edit: &Edit,
        new_id: Uuid,
    ) -> Result<(Uuid, Vec<Tx>), Error> {
        let id = match edit {
            Edit::CreateExplosion {
                name,
                instances,
                translation_mm,
            } => {
                self.new_explosion(new_id, name, instances, *translation_mm)?;
                return Ok((new_id, Vec::new()));
            }
            Edit::SuggestExplosion { name } => {
                self.check_new(new_id)?;
                let suggested = suggested_explosion(self.assembly, self.built, name, new_id);
                if suggested.steps.is_empty() {
                    return Err(problem(untranslated(
                        "The assembly has no parts to take apart.",
                    )));
                }
                self.check_steps(&suggested)?;
                for part in checked_parts(&suggested, &self.built.model)? {
                    self.require_complete_placement(part)?;
                }
                self.session(ItemTool::open(DraftItem::Explosion(suggested), true, false));
                return Ok((new_id, Vec::new()));
            }
            Edit::AddStep { explosion, .. }
            | Edit::EditStep { explosion, .. }
            | Edit::RemoveStep { explosion, .. }
            | Edit::RenameExplosion { explosion, .. }
            | Edit::DuplicateExplosion { explosion }
            | Edit::ReorderStep { explosion, .. }
            | Edit::SetTrails { explosion, .. } => target(explosion)?,
            _ => return Err(Error::Invalid),
        };
        let mut views = self.assembly.explosions().iter().filter(|e| e.id == id);
        let explosion = views.next().ok_or(Error::Stale)?;
        if views.next().is_some() {
            return Err(Error::Invalid);
        }
        // Check before cloning the list. An old step may still have a placement
        // even though one of the parts inside it no longer builds.
        for part in checked_parts(explosion, &self.built.model)? {
            self.require_complete_placement(part)?;
        }
        if let Edit::RenameExplosion { name, .. } = edit {
            let renamed = self.tool().rename(view, ItemId::Explosion(id), name);
            return Ok((id, persistent(renamed)));
        }
        if matches!(edit, Edit::DuplicateExplosion { .. }) {
            self.check_new(new_id)?;
            let copy = duplicated_explosion(self.assembly, id, new_id).ok_or(Error::Failed)?;
            self.check_steps(&copy)?;
            return Ok((new_id, vec![Tx::AddExplosion(copy)]));
        }
        self.session(ItemTool::open(
            DraftItem::Explosion(explosion.clone()),
            false,
            false,
        ));
        let output = match edit {
            Edit::SetTrails { trails, .. } => {
                self.edit(self.tool().set_trails(*trails));
                id
            }
            Edit::AddStep {
                instances,
                translation_mm,
                ..
            } => {
                self.check_new(new_id)?;
                let step = self.explosion_step(new_id, instances, *translation_mm)?;
                self.edit(self.tool().add_step(step));
                new_id
            }
            Edit::EditStep {
                step,
                instances,
                translation_mm,
                ..
            } => self.replace_step(target(step)?, instances, *translation_mm)?,
            Edit::ReorderStep { step, before, .. } => {
                let step = target(step)?;
                let before = before.as_ref().map(target).transpose()?;
                let known = |id: &Uuid| explosion.steps.iter().any(|s| s.id == *id);
                if !known(&step) || !before.as_ref().is_none_or(known) {
                    return Err(Error::Stale);
                }
                let to = before.map_or(StepMove::Last, StepMove::Before);
                self.edit(self.tool().move_step(step, to));
                step
            }
            Edit::RemoveStep { step, .. } => {
                let step = target(step)?;
                if !explosion.steps.iter().any(|s| s.id == step) {
                    return Err(Error::Stale);
                }
                if explosion.steps.len() == 1 {
                    return Err(problem(untranslated(
                        "An exploded view must keep at least one step.",
                    )));
                }
                self.edit(self.tool().delete_step(step));
                step
            }
            _ => return Err(Error::Invalid),
        };
        Ok((output, Vec::new()))
    }
}

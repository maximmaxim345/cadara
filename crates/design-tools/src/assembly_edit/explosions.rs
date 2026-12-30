//! An exploded view adds translations to solved placements. It never writes
//! the placements themselves or changes which view a tab shows.
use super::{
    problem, report::failed_placement, target, Dialog, DraftItem, Edit, Error, ItemTool, Target, Tx,
};
use assembly_module::explosion::{Along, ExplodeStep, Explosion, ExplosionChange, Places};
use design_commands::{
    assembly_edit::{
        explosion_motion, first_explosion_step, MAX_EXPLOSION_REFERENCES, MAX_EXPLOSION_STEPS,
        MAX_STEP_INSTANCES,
    },
    valid_distance_mm,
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
    if explosion.steps.len() > MAX_EXPLOSION_STEPS {
        return Err(Error::TooLarge);
    }
    if explosion.id.is_nil() || explosion.steps.is_empty() {
        return Err(Error::Invalid);
    }
    let mut ids = BTreeSet::from([explosion.id]);
    let mut parts = BTreeSet::new();
    let mut count = 0;
    for step in &explosion.steps {
        if step.instances.len() > MAX_STEP_INSTANCES {
            return Err(Error::TooLarge);
        }
        count += step.instances.len();
        if count > MAX_EXPLOSION_REFERENCES {
            return Err(Error::TooLarge);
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
        return Err(Error::Invalid);
    }
    Ok(parts)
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
        let (direction, distance) = explosion_motion(translation_mm).ok_or(Error::Invalid)?;
        let mut parts = BTreeSet::new();
        for item in instances {
            let part = self.instance(item)?.id;
            self.require_complete_placement(part)?;
            if !parts.insert(part) {
                return Err(Error::Invalid);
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

    pub(super) fn prepare_explosion(
        &mut self,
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
            Edit::AddStep { explosion, .. }
            | Edit::EditStep { explosion, .. }
            | Edit::RemoveStep { explosion, .. }
            | Edit::RenameExplosion { explosion, .. }
            | Edit::SetTrails { explosion, .. } => target(explosion)?,
            _ => return Err(Error::Invalid),
        };
        let mut views = self.assembly.explosions().iter().filter(|e| e.id == id);
        let view = views.next().ok_or(Error::Stale)?;
        if views.next().is_some() {
            return Err(Error::Invalid);
        }
        // Check before cloning the list. An old step may still have a placement
        // even though one of the parts inside it no longer builds.
        for part in checked_parts(view, &self.built.model)? {
            self.require_complete_placement(part)?;
        }
        if let Edit::RenameExplosion { name, .. } = edit {
            return Ok((
                id,
                vec![Tx::EditExplosion {
                    id,
                    change: ExplosionChange::Rename(name.trim().to_owned()),
                }],
            ));
        }
        self.session(ItemTool::open(
            DraftItem::Explosion(view.clone()),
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
            Edit::RemoveStep { step, .. } => {
                let step = target(step)?;
                if !view.steps.iter().any(|s| s.id == step) {
                    return Err(Error::Stale);
                }
                if view.steps.len() == 1 {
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

//! Resolve the desktop's evidence against the Part as it stands at this
//! operation in the batch, before constructing the same draft as a manual pick.
use super::super::inspection::{GeometryKey, Inspection, Source};
use super::super::wire::{part_edit::ChamferSecond, Selection};
use super::{
    bodies, checked, create_feature, datum,
    dialog::{New, Picks},
    flat, id, image, input,
    pattern_changes::Inputs,
    plan_with, profiles, step, wire, BuiltModel, Edit, Error, ModelingOperation, PersistentData,
    Sketch, Tx,
};
use model_cache::{ModelCache, PartStep};
use modeling_module::{
    expression::Parameter,
    inputs::{Halt, ProjectInputs, WalkedStep},
    number::Number,
    operation::{chamfer::Chamfer, extrude::RegionSelection, fillet::Fillet, shell::Shell},
    profile::{build_profile, too_busy_for_regions, RegionRef},
    tool::{
        chamfer::{self, ChamferSwitch, SizeKind},
        fillet::{self, FilletInput},
        kind::Kind,
        shell,
    },
    topo::name::{RefSelector, SubshapeKind, TopoRef},
    ModelingModule,
};
use module::DataSection;
use project::{Attachment, AttachmentId, DataId, ProjectView};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;

// Check the source before building profiles for either live picks or History.
// A stored selection must be reproducible without the host's session keys.
fn region_source(
    (part, outer): (&PersistentData, &[Parameter]),
    id: Uuid,
) -> Result<Sketch, Error> {
    let source = step(part, id)?;
    if source.suppressed {
        return Err(input(untranslated(
            "The sketch is suppressed. Turn it on with suppress before using it.",
        )));
    }
    let mut remaining = profiles::MAX_PROFILE_WORK;
    let sketch = profiles::resolved(part, source, outer, &mut remaining)?;
    if too_busy_for_regions(&sketch) {
        return Err(crate::health::busy_crossings(id));
    }
    Ok(sketch)
}

/// Check the picks for a new Extrude or Revolve against its original sketch.
///
/// The host can replay a receipt after the original handles expire.
/// Every pick must still match exactly, without repair.
///
/// # Errors
/// Rejects unsupported sketches and missing, ambiguous, repeated or altered picks.
pub fn check_region_picks(
    (part, outer): (&PersistentData, &[Parameter]),
    id: Uuid,
    picks: &[RegionRef],
) -> Result<(), Error> {
    if !(1..=wire::MAX_PICKS).contains(&picks.len()) || id.is_nil() {
        return Err(Error::Invalid);
    }
    let sketch = region_source((part, outer), id)?;
    let profile = build_profile(id, &sketch);
    if profile.too_large {
        return Err(Error::TooLarge);
    }
    let mut refs = Vec::with_capacity(picks.len());
    for pick in picks {
        let mut areas = profile.regions.iter().filter(|area| area.key == pick.key);
        let area = areas.next().ok_or(Error::Stale)?;
        if areas.next().is_some() || refs.iter().any(|r: &RegionRef| r.key == pick.key) {
            return Err(Error::Invalid);
        }
        refs.push(profile.pick(area, area.probe));
    }
    if sketch.region_picks(id, refs) != picks {
        return Err(Error::Stale);
    }
    Ok(())
}

/// The Part a command edits, with what its picks were in it.
pub struct Picked<'a> {
    pub part: &'a PersistentData,
    pub inspection: Inspection<'a>,
    pub keys: Vec<&'a GeometryKey>,
}

/// Look up the handles of `picks` in the Part `data` that the host bound to this grant.
///
/// # Errors
/// Reject picks of another document and those the host did not bind.
pub fn picked<'a, 'b>(
    view: &'a Arc<ProjectView>,
    cache: &ModelCache,
    data: DataId,
    picks: impl IntoIterator<Item = &'b Selection>,
    keys: &'a BTreeMap<Uuid, GeometryKey>,
) -> Result<Picked<'a>, Error> {
    let document = view.owner_of(data).ok_or(Error::Stale)?;
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .ok_or_else(|| input(crate::commands::NO_PART))?
        .persistent;
    let keys = picks
        .into_iter()
        .map(|pick| {
            if pick.document != document.uuid() {
                return Err(Error::Stale);
            }
            keys.get(&pick.id).ok_or(Error::Stale)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let inspection = Inspection::open(view, cache, document, Source::Definition(data))
        .map_err(|_| Error::Stale)?;
    Ok(Picked {
        part,
        inspection,
        keys,
    })
}

/// What a Part reads around it while its steps are built again, without the steps the app gave up on.
struct Around<'a> {
    view: &'a ProjectView,
    part: DataId,
    outer: Vec<Parameter>,
    halts: HashMap<PartStep, Halt>,
}

impl ProjectInputs for Around<'_> {
    fn attachment(&self, id: AttachmentId) -> Option<Arc<Attachment>> {
        self.view.attachment(id).cloned()
    }

    fn halted(&self, step: WalkedStep) -> Option<Halt> {
        let part = self.part;
        self.halts.get(&PartStep { part, step }).copied()
    }

    fn outer_parameters(&self, _: &[String]) -> Vec<Parameter> {
        self.outer.clone()
    }
}

/// The Part `part` as the datum `step` finds it, `None` when no later step can have changed that.
fn found_by<'a>(
    view: &'a Arc<ProjectView>,
    cache: &ModelCache,
    part: DataId,
    step: Uuid,
) -> Result<Option<Inspection<'a>>, Error> {
    let document = view.owner_of(part).ok_or(Error::Stale)?;
    let data = view.open_data_by_id::<ModelingModule>(part);
    let steps = data.ok_or(Error::Stale)?.persistent.steps();
    let mut later = steps.iter().skip_while(|s| s.id != step).skip(1);
    if later.all(|s| s.suppressed) {
        return Ok(None);
    }
    let halts = cache.halt_snapshot();
    let around = Around {
        view,
        part,
        outer: model_cache::outer_parameters(view, part),
        halts,
    };
    let earlier = Inspection::open(view, cache, document, Source::Definition(part))
        .and_then(|end| end.before(step, &around));
    earlier.map(Some).map_err(|_| Error::Stale)
}

/// Plan `edit` for the Part `data` as it stands in `view`.
///
/// `keys` holds the handles the host bound to its picks. The edit may also take something from the
/// project around the Part, such as a material.
///
/// # Errors
/// Like [`super::plan`] and [`plan_selected`].
pub fn plan_in(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    data: DataId,
    edit: &Edit,
    seed: Uuid,
    keys: &BTreeMap<Uuid, GeometryKey>,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    if !edit.selections().is_empty() {
        return plan_selected(view, cache, data, edit, seed, keys);
    }
    if matches!(edit, Edit::SetUnits { .. }) && assembly_module::host_of(view, data).is_some() {
        return Err(super::problem(texts::untranslated(
            "A part modeled in an assembly shows its sizes in the units of the assembly. It has none of its own to set.",
        )));
    }
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .ok_or_else(|| input(crate::commands::NO_PART))?
        .persistent;
    let model = crate::inspection::build(cache, view, data)?;
    let inputs = Inputs::of(view, data, &model);
    if matches!(edit, Edit::SetMaterial { .. } | Edit::RemoveMaterial { .. }) {
        let library = materials::library_in(view).and_then(|id| materials::library(view, id));
        let made = bodies::assign(part, &model, library, edit)?;
        return checked((part, &inputs.outer), &model, &inputs, made);
    }
    let new = New {
        part,
        model: &model,
        id: seed,
        picks: Picks::default(),
        inputs: &inputs,
        outer: &inputs.outer,
    };
    let planned = plan_with(new, edit, RegionSelection::All)?;
    if matches!(
        edit,
        Edit::RenameParameter { .. } | Edit::RemoveParameter { .. }
    ) {
        let mut next = part.clone();
        for tx in &planned.0 {
            next.apply(tx.clone());
        }
        super::placements::check_names_read(view, data, part, &next)?;
    }
    Ok(planned)
}

/// Prepare a new feature from handles bound to this grant by the host.
///
/// # Errors
/// Reject missing, stale, ambiguous or repeated picks, including a change
/// to the same Part earlier in the batch.
pub fn plan_selected(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    data: DataId,
    edit: &Edit,
    seed: Uuid,
    keys: &BTreeMap<Uuid, GeometryKey>,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    if seed.is_nil() || !edit.valid() {
        return Err(Error::Invalid);
    }
    let picks = edit.selections();
    let Picked {
        part,
        inspection,
        keys: found,
    } = picked(view, cache, data, picks.iter().copied(), keys)?;
    if found.is_empty() {
        return Err(Error::Invalid);
    }
    let picks = Picks::new(&inspection, keys);
    let inputs = Inputs::of(view, data, inspection.model());
    let new = New {
        part,
        model: inspection.model(),
        id: seed,
        picks,
        inputs: &inputs,
        outer: &inputs.outer,
    };
    if let Edit::Extrude {
        sketch,
        regions: Some(regions),
        ..
    }
    | Edit::Revolve {
        sketch,
        regions: Some(regions),
        ..
    } = edit
    {
        // The regions are the first of the picks.
        let sketch = id(sketch)?;
        let source = region_source((part, &inputs.outer), sketch)?;
        let refs = inspection
            .pick_regions(sketch, &source, &found[..regions.len()])
            .map_err(|_| Error::Stale)?;
        return plan_with(new, edit, RegionSelection::Regions(refs));
    }
    if let (Edit::SetFlatPattern { .. }, [key]) = (edit, &found[..]) {
        let mut base = inspection
            .placed_subshape(key, SubshapeKind::Face)
            .map_err(|_| Error::Stale)?;
        // The dialog stores the face without its place, which only steps keep.
        base.selector = RefSelector::Single;
        let (id, writes, result) = flat::edit(part, inspection.model(), edit, Some(base))?;
        return Ok((writes, id, result));
    }
    if matches!(edit, Edit::Datum { .. } | Edit::EditDatum { .. }) {
        let pick = |pick: &Selection, kind| {
            let placed = inspection.placed_subshape(keys.get(&pick.id).ok_or(Error::Stale)?, kind);
            placed.map_err(|_| Error::Stale)
        };
        let shown = inspection.model();
        // A changed datum reads the Part before the steps after it, but the picks are of the end.
        let earlier = match edit {
            Edit::EditDatum { step, .. } => found_by(view, cache, data, id(step)?)?,
            _ => None,
        };
        let read = datum::Inputs {
            model: earlier.as_ref().map_or(shown, Inspection::model),
            shown,
            pick: &pick,
        };
        let made = datum::plan(part, &read, edit, seed)?;
        return checked((part, new.outer), shown, new.inputs, made);
    }
    if let Edit::EditReferenceImage { step, .. } = edit {
        let earlier = found_by(view, cache, data, id(step)?)?;
        let made = image::plan(new, earlier.as_ref().map(Inspection::model), edit)?;
        return checked((part, &inputs.outer), inspection.model(), &inputs, made);
    }
    match edit {
        Edit::Fillet { .. } | Edit::Chamfer { .. } | Edit::Shell { .. } => {
            let (name, operation) = finish(inspection.model(), edit, seed, picks)?;
            let writes = create_feature(part, seed, name, operation)?;
            Ok((writes, seed, json!({"object":seed})))
        }
        _ => plan_with(new, edit, RegionSelection::All),
    }
}

/// The shapes `selections` stand for, where none can be twice.
fn distinct(picks: Picks, selections: &[Selection]) -> Result<Vec<TopoRef>, Error> {
    let mut shapes = Vec::with_capacity(selections.len());
    for pick in selections {
        let shape = picks.shape(pick)?;
        if shapes.contains(&shape) {
            return Err(input(untranslated(
                "The same face or edge is picked twice. Name each once.",
            )));
        }
        shapes.push(shape);
    }
    Ok(shapes)
}

/// The name and operation of a new Fillet, Chamfer or Shell.
fn finish<'a>(
    model: &BuiltModel,
    edit: &'a Edit,
    seed: Uuid,
    picks: Picks,
) -> Result<(&'a String, ModelingOperation), Error> {
    Ok(match edit {
        Edit::Fillet {
            name,
            edges,
            radius_mm,
            more_sets,
        } => {
            let mut fillet = Fillet {
                radius: *radius_mm,
                ..Fillet::default()
            };
            fillet::take_edges(&mut fillet, FilletInput::Edges, distinct(picks, edges)?);
            for (index, set) in (1_u32..).zip(more_sets) {
                let id = Uuid::new_v5(&seed, &index.to_be_bytes());
                let resolved = fillet.clone();
                fillet::add_set(&mut fillet, id, &resolved);
                let before = fillet.clone();
                let input = FilletInput::SetEdges(id);
                fillet::take_edges(&mut fillet, input, distinct(picks, &set.edges)?);
                fillet::take_from_others(&mut fillet, &before, input, Some(model));
                let mut operation = ModelingOperation::Fillet(fillet);
                Number::RadiusOf(id).set(&mut operation, set.radius_mm);
                let ModelingOperation::Fillet(sized) = operation else {
                    return Err(Error::Failed);
                };
                fillet = sized;
            }
            (name, ModelingOperation::Fillet(fillet))
        }
        Edit::Chamfer {
            name,
            edges,
            distance_mm,
            second,
            flip,
        } => {
            let mut chamfer = Chamfer {
                distance: *distance_mm,
                ..Chamfer::default()
            };
            chamfer::take_edges(&mut chamfer, distinct(picks, edges)?);
            let (kind, sized) = match second {
                None => (SizeKind::Equal, None),
                Some(ChamferSecond::Distance { distance_mm }) => {
                    (SizeKind::Two, Some((Number::SecondDistance, *distance_mm)))
                }
                Some(ChamferSecond::Angle { angle_deg }) => {
                    (SizeKind::Angle, Some((Number::ChamferAngle, *angle_deg)))
                }
            };
            chamfer::set_size_kind(&mut chamfer, kind, *distance_mm, None, &[]);
            chamfer::follow_sides(&mut chamfer, &[], model);
            chamfer.switch(ChamferSwitch::Flipped(*flip));
            let mut operation = ModelingOperation::Chamfer(chamfer);
            if let Some((number, value)) = sized {
                number.set(&mut operation, value);
            }
            operation.place_new_picks(None, model.placing());
            (name, operation)
        }
        Edit::Shell {
            name,
            faces,
            thickness_mm,
        } => {
            let mut shell = Shell {
                faces: distinct(picks, faces)?,
                ..Shell::default()
            };
            shell::wall_inside(&mut shell, *thickness_mm);
            (name, ModelingOperation::Shell(shell))
        }
        _ => return Err(Error::Invalid),
    })
}

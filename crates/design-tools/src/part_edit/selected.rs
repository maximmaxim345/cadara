//! Resolve the desktop's evidence against the Part as it stands at this
//! operation in the batch, before constructing the same draft as a manual pick.
use super::super::inspection::{GeometryKey, Inspection, Source};
use super::super::wire::{part_edit::ChamferSecond, Selection};
use super::{
    bodies, checked, create_feature, datum, dialog::Picks, flat, id, input,
    pattern_changes::Inputs, plan_with, profiles, step, wire, BuiltModel, Edit, Error,
    ModelingOperation, PersistentData, Sketch, Tx,
};
use model_cache::{ModelCache, PartStep};
use modeling_module::{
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
use project::{Attachment, AttachmentId, DataId, DocumentId, ProjectView};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;

// Check the source before building profiles for either live picks or History.
// A stored selection must be reproducible without the host's session keys.
fn region_source(part: &PersistentData, id: Uuid) -> Result<Sketch, Error> {
    let source = step(part, id)?;
    if source.suppressed {
        return Err(input(untranslated(
            "The sketch is suppressed. Turn it on with suppress before using it.",
        )));
    }
    let mut remaining = profiles::MAX_PROFILE_WORK;
    let sketch = profiles::resolved(part, source, &[], &mut remaining)?;
    if too_busy_for_regions(&sketch) {
        return Err(Error::TooLarge);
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
    part: &PersistentData,
    id: Uuid,
    picks: &[RegionRef],
) -> Result<(), Error> {
    if !(1..=wire::MAX_PICKS).contains(&picks.len()) || id.is_nil() {
        return Err(Error::Invalid);
    }
    let sketch = region_source(part, id)?;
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
    pub data: DataId,
    pub part: &'a PersistentData,
    pub inspection: Inspection<'a>,
    pub keys: Vec<&'a GeometryKey>,
}

/// Look up the handles of `picks` that the host bound to this grant.
///
/// # Errors
/// Reject picks of another document and those the host did not bind.
pub fn picked<'a, 'b>(
    view: &'a Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    picks: impl IntoIterator<Item = &'b Selection>,
    keys: &'a BTreeMap<Uuid, GeometryKey>,
) -> Result<Picked<'a>, Error> {
    let root = DocumentId::from_uuid(document);
    let data = view.open_document(root).ok_or(Error::Stale)?.primary();
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .ok_or_else(|| input(crate::commands::NO_PART))?
        .persistent;
    let keys = picks
        .into_iter()
        .map(|pick| {
            if pick.document != document {
                return Err(Error::Stale);
            }
            keys.get(&pick.id).ok_or(Error::Stale)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let inspection =
        Inspection::open(view, cache, root, Source::Definition(data)).map_err(|_| Error::Stale)?;
    Ok(Picked {
        data,
        part,
        inspection,
        keys,
    })
}

/// What a Part reads around it while its steps are built again, without the steps the app gave up on.
struct Around<'a> {
    view: &'a ProjectView,
    part: DataId,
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
}

/// The Part as the datum `step` finds it, `None` when no later step can have changed that.
fn found_by<'a>(
    view: &'a Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    step: Uuid,
) -> Result<Option<Inspection<'a>>, Error> {
    let root = DocumentId::from_uuid(document);
    let part = view.open_document(root).ok_or(Error::Stale)?.primary();
    let data = view.open_data_by_id::<ModelingModule>(part);
    let steps = data.ok_or(Error::Stale)?.persistent.steps();
    let mut later = steps.iter().skip_while(|s| s.id != step).skip(1);
    if later.all(|s| s.suppressed) {
        return Ok(None);
    }
    let halts = cache.halt_snapshot();
    let around = Around { view, part, halts };
    let earlier = Inspection::open(view, cache, root, Source::Definition(part))
        .and_then(|end| end.before(step, &around));
    earlier.map(Some).map_err(|_| Error::Stale)
}

/// Plan `edit` for the Part of `document` as it stands in `view`.
///
/// `keys` holds the handles the host bound to its picks. The edit may also take something from the
/// project around the Part, such as a material.
///
/// # Errors
/// Like [`super::plan`] and [`plan_selected`].
pub fn plan_in(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    edit: &Edit,
    seed: Uuid,
    keys: &BTreeMap<Uuid, GeometryKey>,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    if !edit.selections().is_empty() {
        return plan_selected(view, cache, document, edit, seed, keys);
    }
    let root = DocumentId::from_uuid(document);
    let data = view.open_document(root).ok_or(Error::Stale)?.primary();
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .ok_or_else(|| input(crate::commands::NO_PART))?
        .persistent;
    let model = crate::inspection::build(cache, view, data)?;
    let inputs = Inputs::of(view, data, &model);
    if matches!(edit, Edit::SetMaterial { .. } | Edit::RemoveMaterial { .. }) {
        let library = materials::library_in(view).and_then(|id| materials::library(view, id));
        let made = bodies::assign(part, &model, library, edit)?;
        return checked(part, &model, &inputs, made);
    }
    let all = RegionSelection::All;
    plan_with(part, &model, edit, seed, all, (Picks::default(), &inputs))
}

/// Prepare a new feature from handles bound to this grant by the host.
///
/// # Errors
/// Reject missing, stale, ambiguous or repeated picks, including a change
/// to the same Part earlier in the batch.
pub fn plan_selected(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    edit: &Edit,
    seed: Uuid,
    keys: &BTreeMap<Uuid, GeometryKey>,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    if seed.is_nil() || !edit.valid() {
        return Err(Error::Invalid);
    }
    let picks = edit.selections();
    let Picked {
        data,
        part,
        inspection,
        keys: found,
    } = picked(view, cache, document, picks.iter().copied(), keys)?;
    if found.is_empty() {
        return Err(Error::Invalid);
    }
    let picks = Picks::new(&inspection, keys);
    let inputs = Inputs::of(view, data, inspection.model());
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
        let source = region_source(part, sketch)?;
        let refs = inspection
            .pick_regions(sketch, &source, &found[..regions.len()])
            .map_err(|_| Error::Stale)?;
        return plan_with(
            part,
            inspection.model(),
            edit,
            seed,
            RegionSelection::Regions(refs),
            (picks, &inputs),
        );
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
            Edit::EditDatum { step, .. } => found_by(view, cache, document, id(step)?)?,
            _ => None,
        };
        let read = datum::Inputs {
            model: earlier.as_ref().map_or(shown, Inspection::model),
            shown,
            pick: &pick,
        };
        let made = datum::plan(part, &read, edit, seed)?;
        return checked(part, shown, &inputs, made);
    }
    match edit {
        Edit::Fillet { .. } | Edit::Chamfer { .. } | Edit::Shell { .. } => {
            let (name, operation) = finish(inspection.model(), edit, seed, picks)?;
            let writes = create_feature(part, seed, name, operation)?;
            Ok((writes, seed, json!({"object":seed})))
        }
        _ => plan_with(
            part,
            inspection.model(),
            edit,
            seed,
            RegionSelection::All,
            (picks, &inputs),
        ),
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

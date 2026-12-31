//! Resolve the desktop's evidence against the Part as it stands at this
//! operation in the batch, before constructing the same draft as a manual pick.
use super::super::inspection::{GeometryKey, Inspection, Source};
use super::{
    checked, create_feature, datum, dialog::Picks, flat, id, plan_with, profiles, step, wire, Edit,
    Error, ModelingOperation, PersistentData, Sketch, Tx,
};
use design_commands::Selection;
use model_cache::{ModelCache, PartStep};
use modeling_module::{
    inputs::{Halt, ProjectInputs, WalkedStep},
    operation::{chamfer::Chamfer, extrude::RegionSelection, fillet::Fillet, shell::Shell},
    profile::{build_profile, too_busy_for_regions, RegionRef},
    tool::{
        chamfer,
        fillet::{self, FilletInput},
        shell,
    },
    topo::name::{RefSelector, SubshapeKind, TopoRef},
    ModelingModule,
};
use project::{Attachment, AttachmentId, DataId, DocumentId, ProjectView};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use uuid::Uuid;

// Check the source before building profiles for either live picks or History.
// A stored selection must be reproducible without the host's session keys.
fn region_source(part: &PersistentData, id: Uuid) -> Result<Sketch, Error> {
    let source = step(part, id)?;
    if source.suppressed {
        return Err(Error::Invalid);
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
        .ok_or(Error::Invalid)?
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
    let held = keys;
    let selections = edit.selections();
    let Picked {
        part,
        inspection,
        keys,
    } = picked(view, cache, document, selections.iter().copied(), keys)?;
    if let Edit::Extrude { sketch, .. } | Edit::Revolve { sketch, .. } = edit {
        if keys.is_empty() {
            return Err(Error::Invalid);
        }
        let sketch = id(sketch)?;
        let source = region_source(part, sketch)?;
        let refs = inspection
            .pick_regions(sketch, &source, &keys)
            .map_err(|_| Error::Stale)?;
        return plan_with(
            part,
            inspection.model(),
            edit,
            seed,
            RegionSelection::Regions(refs),
            Picks::default(),
        );
    }
    if let (Edit::SetFlatPattern { .. }, [key]) = (edit, &keys[..]) {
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
            let place = selections.iter().position(|other| *other == pick);
            let key = keys[place.ok_or(Error::Stale)?];
            let placed = inspection.placed_subshape(key, kind);
            placed.map_err(|_| Error::Stale)
        };
        let shown = inspection.model();
        // A changed datum reads the Part before the steps after it, but the picks are of the end.
        let earlier = match edit {
            Edit::EditDatum { step, .. } => found_by(view, cache, document, id(step)?)?,
            _ => None,
        };
        let inputs = datum::Inputs {
            model: earlier.as_ref().map_or(shown, Inspection::model),
            shown,
            pick: &pick,
        };
        let made = datum::plan(part, &inputs, edit, seed)?;
        return checked(part, shown, made);
    }
    let finishes = matches!(
        edit,
        Edit::Fillet { .. } | Edit::Chamfer { .. } | Edit::Shell { .. }
    );
    if !finishes && !keys.is_empty() {
        let picks = Picks::new(&inspection, held);
        let model = inspection.model();
        return plan_with(part, model, edit, seed, RegionSelection::All, picks);
    }
    let kind = match edit {
        Edit::Fillet { .. } | Edit::Chamfer { .. } => SubshapeKind::Edge,
        Edit::Shell { .. } => SubshapeKind::Face,
        _ => return Err(Error::Invalid),
    };
    let mut picks = Vec::with_capacity(keys.len());
    for key in keys {
        let placed = inspection
            .placed_subshape(key, kind)
            .map_err(|_| Error::Stale)?;
        if picks.contains(&placed) {
            return Err(Error::Invalid);
        }
        picks.push(placed);
    }
    let (name, operation) = on_picks(edit, picks)?;
    let writes = create_feature(part, seed, name, operation)?;
    Ok((writes, seed, json!({"object":seed})))
}

/// The name and the inputs of a feature made of the edges or faces `picks`.
fn on_picks(edit: &Edit, picks: Vec<TopoRef>) -> Result<(&str, ModelingOperation), Error> {
    Ok(match edit {
        Edit::Fillet {
            name, radius_mm, ..
        } => (name, {
            let mut fillet = Fillet {
                radius: *radius_mm,
                ..Fillet::default()
            };
            fillet::take_edges(&mut fillet, FilletInput::Edges, picks);
            ModelingOperation::Fillet(fillet)
        }),
        Edit::Chamfer {
            name, distance_mm, ..
        } => {
            let mut chamfer = Chamfer {
                distance: *distance_mm,
                ..Chamfer::default()
            };
            chamfer::take_edges(&mut chamfer, picks);
            (name, ModelingOperation::Chamfer(chamfer))
        }
        Edit::Shell {
            name, thickness_mm, ..
        } => {
            let mut shell = Shell {
                faces: picks,
                ..Shell::default()
            };
            shell::wall_inside(&mut shell, *thickness_mm);
            (name, ModelingOperation::Shell(shell))
        }
        _ => return Err(Error::Invalid),
    })
}

//! Edges of the model projected into a sketch, decided by the tool the desktop uses.
use super::{
    editor, id, modify::LISTED, plan_with, problem, reserved, wire, Change, Edit, Editor, Entity,
    Error, PersistentData, SubshapeKind, TopoRef, Tx,
};
use crate::input;
use crate::{inspection::GeometryKey, part_edit};
use design_commands::SelectionKind;
use model_cache::ModelCache;
use modeling_module::{
    inputs::ProjectInputs,
    operation::sketch::{projected_point_ids, projection_points, Sketch},
    persistent_data::BuiltModel,
    tool::sketch_projection,
    ModelingModule,
};
use module::DataSection;
use project::{DocumentId, ProjectView};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};
use texts::untranslated;
use uuid::Uuid;

/// `shown` for the projections `edited` keeps, each on points of its own where the edit deleted
/// the projection that placed a corner they shared. The next build puts them there as well.
pub(super) fn kept_projections(shown: &Sketch, edited: &Sketch) -> Sketch {
    let mut out = shown.clone();
    let projections = |sketch: &Sketch| -> HashSet<Uuid> {
        let edges = sketch.entities.iter();
        edges
            .filter(|(_, entity)| matches!(entity, Entity::Projected { .. }))
            .map(|(id, _)| *id)
            .collect()
    };
    let kept = projections(edited);
    let placed: HashSet<Uuid> = kept.iter().flat_map(|id| projection_points(*id)).collect();
    let mut own = Vec::new();
    for (id, entity) in &mut out.entities {
        if !kept.contains(id) {
            continue;
        }
        let ends = match entity {
            Entity::Line { start, end }
            | Entity::Arc { start, end, .. }
            | Entity::EllipticalArc { start, end, .. } => [start, end],
            Entity::Curve(curve) => match &mut curve.ends {
                Some([start, end]) => [start, end],
                None => continue,
            },
            _ => continue,
        };
        for (end, own_id) in ends.into_iter().zip(projected_point_ids(*id)) {
            if placed.contains(end) {
                continue;
            }
            if let Some((_, point)) = shown.points.iter().find(|(point, _)| point == end) {
                own.push((own_id, *point));
                *end = own_id;
            }
        }
    }
    out.points.extend(own);
    out
}

/// Plan `edit` for a sketch of the Part of `document` as it stands in `view`, which also has the
/// files its steps and texts read. `keys` holds the handles the host bound to its picks.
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
        .ok_or(Error::Invalid)?
        .persistent;
    let model = crate::inspection::build(cache, view, data)?;
    let inputs = part_edit::Inputs::of(view, data, &model);
    plan_with(part, &model, edit, seed, &inputs)
}

/// Plans a sketch edit with picks of the model, from handles the host bound to this grant.
///
/// # Errors
/// Rejects missing, stale or repeated picks, those of another document and what the edit refuses.
pub fn plan_selected(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    edit: &Edit,
    seed: Uuid,
    keys: &BTreeMap<Uuid, GeometryKey>,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    let Edit::Project { sketch, picks } = edit else {
        return Err(Error::Invalid);
    };
    if !edit.valid() {
        return Err(Error::Invalid);
    }
    let found = part_edit::picked(view, cache, document, picks, keys)?;
    let mut placed = Vec::with_capacity(picks.len());
    for (pick, key) in picks.iter().zip(found.keys) {
        let kind = match pick.kind {
            SelectionKind::Edge => SubshapeKind::Edge,
            SelectionKind::Face => SubshapeKind::Face,
            _ => {
                return Err(input(untranslated(
                    "picks takes edges and faces of geometry, no other kind of selection.",
                )))
            }
        };
        let shape = found
            .inspection
            .placed_subshape(key, kind)
            .map_err(|_| Error::Stale)?;
        if placed.contains(&(kind, shape.clone())) {
            return Err(input(untranslated("picks names one edge or face twice.")));
        }
        placed.push((kind, shape));
    }
    let model = found.inspection.model();
    let inputs = part_edit::Inputs::of(view, found.data, model);
    plan_projection(found.part, model, id(sketch)?, &placed, seed, &inputs)
}

/// Plans the edges `picks` name, and those around the faces they name, as projections in `sketch`
/// that follow the model.
///
/// Each pick is from `model`, this build of the whole part, which read `inputs` of its project.
///
/// # Errors
/// Refuses an edge that is made after the sketch, lies on it already or has no projection there.
pub fn plan_projection(
    part: &PersistentData,
    model: &BuiltModel,
    sketch: Uuid,
    picks: &[(SubshapeKind, TopoRef)],
    seed: Uuid,
    inputs: &dyn ProjectInputs,
) -> Result<(Vec<Tx>, Uuid, Value), Error> {
    if seed.is_nil() || reserved(seed) || !(1..=wire::MAX_PICKS).contains(&picks.len()) {
        return Err(Error::Invalid);
    }
    let editor = editor(part, model, sketch, seed, true, inputs)?;
    let planned = editor.projection(part, picks)?;
    editor.finish(part, None, false, planned)
}

impl Editor<'_> {
    fn projection(
        &self,
        part: &PersistentData,
        picks: &[(SubshapeKind, TopoRef)],
    ) -> Result<(Uuid, Vec<Tx>, Value), Error> {
        // The sketch only sees what the steps before it made, so the picks have to be there as
        // they are now. The desktop shows that state while it edits the sketch.
        let mut earlier = part.clone();
        let later = part.steps().iter().skip_while(|s| s.id != self.step.id);
        for step in later.skip(1).filter(|s| !s.suppressed) {
            earlier.apply(Tx::Suppress {
                step_id: step.id,
                suppressed: true,
            });
        }
        let built = earlier.build_with(self.inputs);
        for (_, reference) in picks {
            let there = built.names.resolve(&reference.name).iter();
            if !there
                .clone()
                .any(|live| live.fingerprint.distance(&reference.fingerprint) < 1e-9)
            {
                return Err(problem(untranslated(
                    "A picked edge or face does not exist yet where the sketch is in the tree.",
                )));
            }
        }
        let mut first = Some(self.seed);
        let mut next = self.profile().sub_ids();
        let (mut changes, refusals) = sketch_projection::project(
            self.stored,
            self.step.id,
            &built,
            picks.iter().cloned(),
            || first.take().unwrap_or_else(&mut next),
        );
        if let Some(refusal) = refusals.into_iter().next() {
            return Err(Error::Design(refusal));
        }
        if changes.is_empty() {
            return Err(problem(untranslated(
                "The sketch holds these edges already.",
            )));
        }
        self.room_for(changes.len())?;
        // As the desktop does, give each edge the place that its later repair holds to.
        if !sketch_projection::place(&built, &mut changes) {
            return Err(Error::Stale);
        }
        let added = |change: &Change| match change {
            Change::AddEntity { id, .. } => Some(*id),
            _ => None,
        };
        let curves: Vec<Uuid> = changes.iter().filter_map(added).collect();
        let writes = self.transactions(part, changes, vec![])?;
        let report = json!({
            "curves": curves[..curves.len().min(LISTED)],
            "curve_count": curves.len(),
        });
        Ok((self.seed, writes, report))
    }
}

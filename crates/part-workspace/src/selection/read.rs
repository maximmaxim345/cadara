//! How the picks of the view are read into the inputs of a step and a step's inputs shown as picks.

use super::{put_axis, sketch_of, to_pick, Chaining, PickField};
use modeling_module::body::{replace_ids, Body, BodyId};
use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::{
    extrude::{ExtrudeExtent, RegionSelection},
    gear::{Gear, GearCenter},
    hole::Hole,
    loft::{Loft, LoftPoint},
    pattern::AxisRef,
    point::PointRef,
    sketch::{PlaneFrame, Point2D, Sketch, SketchEntity, SketchPlane},
    sweep::{CurveChain, PathCurve, Sweep},
    ModelingOperation,
};
use modeling_module::persistent_data::{BuiltModel, RoundSeat, Step};
use modeling_module::profile::{shown_profile, Profile, RegionLookup, RegionRef};
use modeling_module::tool::sizes::Rounding;
use modeling_module::tool::{gear, hole, loft};
use modeling_module::topo::name::{NameTag, RegionKey, SubshapeKind, TopoName, TopoRef};
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::state::{
    ModelingViewportState, PointPick, SelectedPick, SnapPick, ViewState,
};
use uuid::Uuid;

/// What reading picks into a field may look up.
pub(super) struct ReadContext<'a> {
    pub(super) steps: &'a [Step],
    /// The sketches as the model solved them, with their projections.
    pub(super) sketches: &'a [(Uuid, Sketch)],
    pub(super) inputs: &'a dyn ProjectInputs,
    pub(super) draft_id: Uuid,
    pub(super) model: &'a BuiltModel,
    pub(super) gives_axis: &'a dyn Fn(&AxisRef) -> bool,
    /// Whether an edge is a circle or a part of one.
    pub(super) is_round: &'a dyn Fn(&TopoRef) -> bool,
    /// What a hole at the center of a circular edge sits on, on the given flat face or the one it bounds.
    pub(super) circle_center: &'a dyn Fn(&TopoRef, Option<&TopoRef>) -> Option<PointPick>,
    /// Whether the pick is the wall of a rod or a hole.
    pub(super) round: &'a dyn Fn(&SelectedPick) -> bool,
    pub(super) body_of: &'a dyn Fn(&TopoName) -> Option<Body>,
    pub(super) body_faces: &'a dyn Fn(&BodyId) -> Vec<TopoRef>,
    pub(super) vertex_of: &'a dyn Fn(&SnapPick) -> Option<TopoRef>,
    pub(super) rounding: Rounding,
    /// The edges carrying on smoothly from an edge and the edge itself, `None` when it is gone.
    pub(super) edge_chain: &'a dyn Fn(&TopoRef) -> Option<Vec<TopoRef>>,
    /// Whether an edge is still there in one piece.
    pub(super) holds_edge: &'a dyn Fn(&TopoRef) -> bool,
}

impl ReadContext<'_> {
    /// The id the body picked as `id` has now, `None` when it is gone.
    pub(super) fn body_now(&self, id: &BodyId) -> Option<BodyId> {
        self.model.body(id).map(|body| body.id.clone())
    }
}

/// Picks every body with a picked face and selects all its faces. A face
/// clicked off a picked body unpicks the whole body.
pub(super) fn read_bodies(
    bodies: &mut Vec<BodyId>,
    state: &mut ModelingViewportState,
    context: &ReadContext,
) {
    // A body found again under another id is one the picks below may name.
    replace_ids(bodies, |id| context.body_now(id));
    let picked: Vec<TopoName> = state
        .view
        .selected
        .iter()
        .filter(|p| p.kind == SubshapeKind::Face)
        .map(|p| p.name.clone())
        .collect();
    let (mut kept, dropped): (Vec<BodyId>, Vec<BodyId>) =
        std::mem::take(bodies).into_iter().partition(|id| {
            (context.body_faces)(id)
                .iter()
                .all(|face| picked.contains(&face.name))
        });
    for name in &picked {
        if let Some(body) = (context.body_of)(name) {
            if !dropped.contains(&body.id) && !kept.contains(&body.id) {
                kept.push(body.id);
            }
        }
    }
    state.view.selected = kept
        .iter()
        .flat_map(|id| (context.body_faces)(id))
        .map(|face| to_pick(&face, SubshapeKind::Face))
        .collect();
    *bodies = kept;
}

/// The picked points a step can store.
pub(super) fn picked_points(state: &ModelingViewportState) -> Vec<PointRef> {
    let picked = state.view.picked_points.iter();
    picked.filter_map(PointPick::reference).collect()
}

/// The centers of the circular edges and sketch circles picked in `view`.
pub(super) fn centers_of(view: &ViewState, context: &ReadContext) -> Vec<PointRef> {
    let edges = view
        .selected
        .iter()
        .filter(|p| p.kind == SubshapeKind::Edge)
        .map(|p| PointRef::CircleCenter(Box::new(p.reference())))
        .filter(|center| context.model.point_at(center).is_some());
    let circles = view.picked_curves.iter().filter_map(|&(sketch, curve)| {
        let point = curve_center(context, sketch, curve)?;
        Some(PointRef::SketchPoint { sketch, point })
    });
    edges.chain(circles).collect()
}

/// Drops the round edges and sketch circles from `view` whose centers are among `points`.
pub(super) fn drop_centers(view: &mut ViewState, points: &[PointRef], context: &ReadContext) {
    let taken = |point: &PointRef| points.iter().any(|p| p.is_same(point));
    view.selected.retain(|p| {
        p.kind != SubshapeKind::Edge || !taken(&PointRef::CircleCenter(Box::new(p.reference())))
    });
    view.picked_curves.retain(|&(sketch, curve)| {
        curve_center(context, sketch, curve)
            .is_none_or(|point| !taken(&PointRef::SketchPoint { sketch, point }))
    });
}

/// Whether `pick` is an edge that gives an axis without being circular.
pub(super) fn is_straight(pick: &SelectedPick, context: &ReadContext) -> bool {
    let edge = || Box::new(pick.reference());
    pick.kind == SubshapeKind::Edge
        && (context.gives_axis)(&AxisRef::Edge(edge()))
        && context
            .model
            .point_at(&PointRef::CircleCenter(edge()))
            .is_none()
}

/// The axis of the first picked sketch line, else of the first picked edge or
/// face that gives one, else the normal of the first picked datum, dropping every other pick.
pub(super) fn read_axis(
    field: PickField,
    operation: &mut ModelingOperation,
    state: &mut ModelingViewportState,
    context: &ReadContext,
) {
    let of_pick = |pick: &SelectedPick| match pick.kind {
        SubshapeKind::Edge => AxisRef::Edge(Box::new(pick.reference())),
        _ => AxisRef::Face(Box::new(pick.reference())),
    };
    let reference = if let Some((sketch, entity)) = read_line(state, context.steps) {
        state.view.selected = Shared::default();
        state.view.selected_datums.clear();
        Some(AxisRef::SketchLine { sketch, entity })
    } else {
        let pick = state
            .view
            .selected
            .iter()
            .find(|pick| (context.gives_axis)(&of_pick(pick)))
            .cloned();
        state.view.selected.retain(|p| Some(p) == pick.as_ref());
        let datum = pick
            .is_none()
            .then(|| {
                state
                    .view
                    .selected_datums
                    .iter()
                    .copied()
                    .find(|d| (context.gives_axis)(&AxisRef::Datum(*d)))
            })
            .flatten();
        state.view.selected_datums.retain(|d| Some(*d) == datum);
        pick.as_ref()
            .map(of_pick)
            .or_else(|| datum.map(AxisRef::Datum))
    };
    if let Some(reference) = reference {
        put_axis(field, operation, reference, context.model);
    }
}

/// The first picked sketch line, dropping every other curve pick.
pub(super) fn read_line(state: &mut ModelingViewportState, steps: &[Step]) -> Option<(Uuid, Uuid)> {
    state.view.picked_curves.retain(|(sketch, entity)| {
        sketch_of(steps, *sketch).is_some_and(|s| {
            s.entities
                .iter()
                .any(|(id, e)| id == entity && matches!(e, SketchEntity::Line { .. }))
        })
    });
    let first = *state.view.picked_curves.first()?;
    state.view.picked_curves = vec![first];
    Some(first)
}

/// The first picked datum as a plane, dropping every other pick.
pub(super) fn read_datum(state: &mut ModelingViewportState) -> Option<SketchPlane> {
    let datum = *state.view.selected_datums.first()?;
    state.view.selected_datums = vec![datum];
    state.view.selected = Shared::default();
    Some(SketchPlane::Datum(datum))
}

/// A datum picked into the End face field in place of `current`, dropping every other pick.
pub(super) fn read_end_datum(
    state: &mut ModelingViewportState,
    current: &ExtrudeExtent,
) -> Option<Uuid> {
    let held = match current {
        ExtrudeExtent::UpToDatum(id) => Some(*id),
        _ => None,
    };
    let datum = state
        .view
        .selected_datums
        .iter()
        .copied()
        .find(|id| Some(*id) != held)
        .or_else(|| {
            held.filter(|id| {
                state.view.selected.is_empty() && state.view.selected_datums.contains(id)
            })
        })?;
    state.view.selected_datums = vec![datum];
    state.view.selected.clear();
    Some(datum)
}

/// The newest picked flat face as a plane, dropping every other face pick.
pub(super) fn read_face_plane(
    state: &mut ModelingViewportState,
    current: &SketchPlane,
) -> Option<SketchPlane> {
    state.view.selected.retain(|p| p.planar);
    let current = match current {
        SketchPlane::Face { reference, .. } => Some(&reference.name),
        _ => None,
    };
    let pick = read_newest_pick(state, current)?;
    Some(SketchPlane::Face {
        reference: Box::new(pick.reference()),
        frame_hint: PlaneFrame::new(pick.fingerprint.centroid, [1.0, 0.0, 0.0]),
    })
}

/// Picks `edges` in the view.
pub(super) fn show_edges(state: &mut ModelingViewportState, edges: &[TopoRef]) {
    let picks = edges.iter().map(|r| to_pick(r, SubshapeKind::Edge));
    state.view.selected.extend(picks);
}

/// The newest pick other than the one named `current`, dropping every other pick.
pub(super) fn read_newest_pick(
    state: &mut ModelingViewportState,
    current: Option<&TopoName>,
) -> Option<SelectedPick> {
    if state.view.selected.len() > 1 {
        state.view.selected.retain(|p| Some(&p.name) != current);
    }
    let pick = state.view.selected.first()?.clone();
    state.view.selected.retain(|p| *p == pick);
    Some(pick)
}

/// A reference to the first region of a sketch, to show a loft section, without a boundary while the sketch shows no regions.
pub(super) fn first_region(
    steps: &[Step],
    sketch_id: Uuid,
    inputs: &dyn ProjectInputs,
) -> Option<RegionRef> {
    let sketch = sketch_of(steps, sketch_id)?;
    if let Some(profile) = shown_profile(sketch_id, sketch, inputs) {
        let first = profile.all_regions().next()?;
        return Some(profile.pick(first, first.probe));
    }
    let key = RegionKey {
        sketch: sketch_id,
        boundary: Vec::new(),
        ordinal: 0,
    };
    Some(RegionRef::new(key, Point2D::new(0.0, 0.0)))
}

/// Turns a click on the draft's own pulled face preview into unpicking its source face.
pub(super) fn unpick_pulled_sources(state: &mut ModelingViewportState, draft_id: Uuid) {
    let own: Vec<SelectedPick> = state
        .view
        .selected
        .iter()
        .filter(|p| p.name.step == draft_id)
        .cloned()
        .collect();
    for pick in own {
        state.view.selected.shift_remove(&pick);
        if matches!(
            pick.name.tag,
            NameTag::FaceExtrudeCap { .. } | NameTag::FaceExtrudeSide { .. }
        ) {
            if let Some(source) = pick.name.parents.first() {
                state.view.selected.retain(|p| p.name != *source);
            }
        }
    }
}

/// The picks of a step in its sketch as it is now.
pub(super) struct HeldRegions {
    /// The regions each pick covers now, none for a copy its pattern no longer makes, `None` when it is lost.
    pub(super) covered: Vec<Option<Vec<RegionRef>>>,
    /// Every region of the sketch.
    pub(super) regions: Vec<RegionKey>,
}

/// What the picks `held` cover in a sketch with its regions.
pub(super) fn held_regions(
    (sketch, profile): (&Sketch, Profile),
    held: &[RegionRef],
) -> HeldRegions {
    let mut lookup = RegionLookup::new(&profile, sketch);
    let mut covered = |r: &RegionRef| {
        let mut refs: Vec<RegionRef> = Vec::new();
        for region in lookup.pick(r)?.regions {
            // Every letter of a text picks the whole text.
            let pick = profile.pick(region, region.probe);
            if refs.iter().all(|known| known.key != pick.key) {
                let pattern = r.pattern;
                refs.push(RegionRef { pattern, ..pick });
            }
        }
        // A text without a word now stays picked.
        if refs.is_empty() && r.key.text().is_some_and(|text| sketch.text(text).is_some()) {
            refs.push(r.clone());
        }
        Some(refs)
    };
    let texts = profile.texts.iter();
    let texts = texts.filter_map(|text| {
        let letter = text.letters.regions.first()?;
        Some(RegionKey::of_text(letter.key.sketch, text.text))
    });
    HeldRegions {
        covered: held.iter().map(&mut covered).collect(),
        regions: (profile.regions.iter().map(|r| r.key.clone()))
            .chain(texts)
            .collect(),
    }
}

/// Drops a `held` pick the sketch lost for each region picked anew, so picking again repairs the step, and the copies a pattern it follows no longer makes.
pub(super) fn replace_lost(
    picks: &mut Vec<(Uuid, RegionRef)>,
    held: &[RegionRef],
    now: &HeldRegions,
) {
    let (mut lost, mut dropped, mut covered) = (Vec::new(), Vec::new(), Vec::new());
    for (r, regions) in held.iter().zip(&now.covered) {
        match regions {
            None => lost.push(&r.key),
            Some(regions) if regions.is_empty() => dropped.push(&r.key),
            Some(regions) => covered.extend(regions.iter().map(|region| &region.key)),
        }
    }
    // A pick from before the sketch changed may name no region now, only one clicked since does.
    let anew = |r: &RegionRef| !covered.contains(&&r.key) && now.regions.contains(&r.key);
    let mut replaced = picks.iter().filter(|(_, r)| anew(r)).count();
    picks.retain(|(_, r)| {
        let replace = replaced > 0 && lost.contains(&&r.key);
        replaced -= usize::from(replace);
        !replace && !dropped.contains(&&r.key)
    });
}

/// The sketch `sketch_id` as the walk built it, with its regions unless it has too many crossings to show them.
pub(super) fn sketch_profile<'a>(
    state: &'a ModelingViewportState,
    sketch_id: Uuid,
    steps: &'a [Step],
    inputs: &dyn ProjectInputs,
) -> Option<(&'a Sketch, Profile)> {
    let walked = state
        .tools
        .walked_sketches
        .iter()
        .find(|(id, _, _)| *id == sketch_id)
        .map(|(_, _, walked)| walked);
    let sketch = walked.or_else(|| sketch_of(steps, sketch_id))?;
    Some((sketch, shown_profile(sketch_id, sketch, inputs)?))
}

/// The picked regions of the latest pick's sketch, marked with the patterns they cover, and that sketch.
///
/// A `held` reference found again stays as it is while every region it covers now stays picked.
pub(super) fn read_profiles(
    state: &mut ModelingViewportState,
    sketch_id: Uuid,
    held: &RegionSelection,
    context: &ReadContext,
) -> (Uuid, RegionSelection) {
    let sketch = state
        .view
        .picked_regions
        .last()
        .map_or(sketch_id, |(sketch, _)| *sketch);
    state.view.picked_regions.retain(|(s, _)| *s == sketch);
    let held = match held {
        RegionSelection::Regions(held) if sketch == sketch_id => held.as_slice(),
        _ => &[],
    };
    let now = (!held.is_empty())
        .then(|| sketch_profile(state, sketch, context.steps, context.inputs))
        .flatten()
        .map(|shown| held_regions(shown, held));
    if let Some(now) = &now {
        replace_lost(&mut state.view.picked_regions, held, now);
    }
    let mut refs: Vec<RegionRef> = state
        .view
        .picked_regions
        .iter()
        .map(|(_, r)| r.clone())
        .collect();
    // Regions are picked in the sketch the walk built, with counts its expressions resolved.
    let walked = state
        .tools
        .walked_sketches
        .iter()
        .find(|(id, _, _)| *id == sketch)
        .map(|(_, _, walked)| walked);
    if let Some(source) = walked.or_else(|| sketch_of(context.steps, sketch)) {
        refs = source.region_picks(sketch, refs);
    }
    for (stored, covered) in held.iter().zip(now.into_iter().flat_map(|now| now.covered)) {
        let covered = covered.unwrap_or_default();
        let sought = stored.sought();
        let found_again = covered.iter().all(|r| r.key != sought.key);
        let kept = |key: &RegionKey| refs.iter().position(|r| r.key == *key);
        if found_again && !covered.is_empty() && covered.iter().all(|r| kept(&r.key).is_some()) {
            let at = (covered.iter().filter_map(|r| kept(&r.key)).min())
                .expect("every covered region is picked");
            refs.retain(|r| covered.iter().all(|c| c.key != r.key));
            refs.insert(at.min(refs.len()), stored.clone());
        }
    }
    (sketch, RegionSelection::Regions(refs))
}

/// Every region the stored references cover now, so both pieces of a split region show picked.
pub fn seed_regions(
    state: &ModelingViewportState,
    sketch_id: Uuid,
    list: &[RegionRef],
    steps: &[Step],
    inputs: &dyn ProjectInputs,
) -> Vec<(Uuid, RegionRef)> {
    regions_in(
        sketch_profile(state, sketch_id, steps, inputs),
        sketch_id,
        list,
    )
}

/// The regions the picks `list` cover in the sketch `shown` with its regions, the picks themselves without one.
pub(super) fn regions_in(
    shown: Option<(&Sketch, Profile)>,
    sketch_id: Uuid,
    list: &[RegionRef],
) -> Vec<(Uuid, RegionRef)> {
    let Some(now) = shown.map(|shown| held_regions(shown, list)) else {
        return list.iter().map(|r| (sketch_id, r.clone())).collect();
    };
    let mut seeded: Vec<(Uuid, RegionRef)> = Vec::new();
    for (r, covered) in list.iter().zip(now.covered) {
        match covered {
            Some(covered) if covered.iter().all(|region| region.key != r.key) => {
                for region in covered {
                    if seeded.iter().all(|(_, s)| s.key != region.key) {
                        seeded.push((sketch_id, region));
                    }
                }
            }
            _ => seeded.push((sketch_id, r.clone())),
        }
    }
    seeded
}

/// Tangent chains with `chain` selection, single curves without.
pub(super) fn tangent(chain: bool) -> Option<Chaining> {
    chain.then_some(|walked, _, entity| walked.tangent_chain(entity))
}

/// A picked curve takes its `chain` into the field, unpicking a curve of the chain drops it.
/// Without chain selection the picked curves of the newest pick's sketch fill the field.
pub(super) fn read_chain(
    (chain_sketch, curves): (&mut Uuid, &mut Vec<Uuid>),
    chain: Option<Chaining>,
    state: &mut ModelingViewportState,
    steps: &[Step],
) {
    let held: Vec<(Uuid, Uuid)> = curves.iter().map(|e| (*chain_sketch, *e)).collect();
    let newest = state
        .view
        .picked_curves
        .iter()
        .rev()
        .find(|c| !held.contains(c))
        .copied();
    let Some(chain) = chain else {
        if let Some((sketch, _)) = newest {
            *chain_sketch = sketch;
        }
        *curves = state
            .view
            .picked_curves
            .iter()
            .filter(|(sketch, _)| sketch == chain_sketch)
            .map(|(_, entity)| *entity)
            .collect();
        state.view.picked_curves = curves.iter().map(|e| (*chain_sketch, *e)).collect();
        return;
    };
    if let Some((sketch, entity)) = newest {
        let walked = state
            .tools
            .walked_sketches
            .iter()
            .find(|(id, _, _)| *id == sketch)
            .map(|(_, _, walked)| walked);
        *chain_sketch = sketch;
        *curves = sketch_of(steps, sketch).map_or_else(
            || vec![entity],
            |stored| chain(walked.unwrap_or(stored), stored, entity),
        );
    } else if held.iter().any(|c| !state.view.picked_curves.contains(c)) {
        curves.clear();
    }
    state.view.picked_curves = curves.iter().map(|e| (*chain_sketch, *e)).collect();
}

/// The tangent chain of a curve of `sketch` as the walk built the sketch.
pub(super) fn sketch_chain(
    state: &ModelingViewportState,
    steps: &[Step],
    sketch: Uuid,
    curve: Uuid,
) -> Vec<Uuid> {
    (state.tools.walked_sketches.iter())
        .find(|(id, _, _)| *id == sketch)
        .map(|(_, _, walked)| walked)
        .or_else(|| sketch_of(steps, sketch))
        .map_or_else(|| vec![curve], |s| s.tangent_chain(curve))
}

/// A picked curve or edge takes its smooth chain into the path, unpicking one of the chain drops
/// it. Without chain selection every picked curve and edge joins the path.
pub(super) fn read_path(
    sweep: &mut Sweep,
    state: &mut ModelingViewportState,
    context: &ReadContext,
) {
    let held = sweep.path_curves();
    let is_pick = |curve: &PathCurve, pick: &SelectedPick| {
        matches!(curve, PathCurve::Edge { reference, .. }
            if reference.name == pick.name && reference.fingerprint == pick.fingerprint)
    };
    let edge = |reference: TopoRef| {
        let pick = to_pick(&reference, SubshapeKind::Edge);
        // An edge picked again keeps the id its swept faces are named by.
        (held.iter().find(|c| is_pick(c, &pick)).cloned()).unwrap_or_else(|| PathCurve::Edge {
            id: Uuid::new_v4(),
            reference: Box::new(reference),
        })
    };
    let (kept, unpicked): (Vec<PathCurve>, Vec<PathCurve>) =
        held.iter().cloned().partition(|curve| match curve {
            PathCurve::Sketch { sketch, curve } => {
                state.view.picked_curves.contains(&(*sketch, *curve))
            }
            PathCurve::Edge { .. } => state.view.selected.iter().any(|p| is_pick(curve, p)),
        });
    let mut new: Vec<PathCurve> = (state.view.selected.iter())
        .filter(|p| p.kind == SubshapeKind::Edge && held.iter().all(|c| !is_pick(c, p)))
        .map(|p| edge(p.reference()))
        .collect();
    let last = |curve: &PathCurve| {
        matches!(curve, PathCurve::Edge { reference, .. }
            if state.view.last_pick().is_some_and(|pick| pick.name == reference.name))
    };
    new.sort_by_key(last);
    new.extend(
        (state.view.picked_curves.iter())
            .map(|&(sketch, curve)| PathCurve::Sketch { sketch, curve })
            .filter(|curve| !held.contains(curve)),
    );
    let gone = |curve: &PathCurve| {
        matches!(curve, PathCurve::Edge { reference, .. }
            if !(context.holds_edge)(reference))
    };
    let chain = |curve: PathCurve| match curve {
        PathCurve::Sketch { sketch, curve } => sketch_chain(state, context.steps, sketch, curve)
            .into_iter()
            .map(|curve| PathCurve::Sketch { sketch, curve })
            .collect(),
        PathCurve::Edge { ref reference, .. } => (context.edge_chain)(reference).map_or_else(
            || vec![curve.clone()],
            |chain| chain.into_iter().map(edge).collect(),
        ),
    };
    let curves = if !sweep.chain {
        kept.into_iter().chain(new).collect()
    } else if let Some(newest) = new.pop() {
        chain(newest)
    } else if let Some(clicked) = unpicked.into_iter().find(|curve| !gone(curve)) {
        // A click on what is left of a path with lost edges picks the path again.
        if held.iter().any(gone) {
            chain(clicked)
        } else {
            Vec::new()
        }
    } else {
        held
    };
    show_path(&curves, state);
    sweep.set_path_curves(curves);
}

/// Shows the curves of a path as viewport picks.
pub(super) fn show_path(curves: &[PathCurve], state: &mut ModelingViewportState) {
    state.view.picked_curves.clear();
    state.view.selected = Shared::default();
    for curve in curves {
        match curve {
            PathCurve::Sketch { sketch, curve } => {
                state.view.picked_curves.push((*sketch, *curve));
            }
            PathCurve::Edge { reference, .. } => {
                (state.view.selected).insert(to_pick(reference, SubshapeKind::Edge));
            }
        }
    }
}

pub fn chain_picks(chain: &CurveChain) -> Vec<(Uuid, Uuid)> {
    chain.curves.iter().map(|c| (chain.sketch, *c)).collect()
}

/// Sketch `id` with its projections as the model solved it, else as stored.
pub(super) fn solved_sketch<'a>(context: &ReadContext<'a>, id: Uuid) -> Option<&'a Sketch> {
    let solved = context.sketches.iter().find(|(s, _)| *s == id);
    solved
        .map(|(_, sketch)| sketch)
        .or_else(|| sketch_of(context.steps, id))
}

/// The center point of a drawn or projected sketch circle, arc or ellipse.
pub(super) fn curve_center(context: &ReadContext, sketch: Uuid, curve: Uuid) -> Option<Uuid> {
    solved_sketch(context, sketch)?
        .entities
        .iter()
        .find(|(id, _)| *id == curve)?
        .1
        .center()
}

/// One section per sketch in pick order, a region or the sketch's Point. The newer of both replaces the other.
pub(super) fn read_sections(loft: &mut Loft, state: &mut ModelingViewportState) {
    let view = &mut *state.view;
    let mut points: Vec<LoftPoint> = Vec::new();
    view.picked_points.retain(|pick| match *pick {
        PointPick::Sketch { sketch, point }
            if points.iter().all(|p| p.sketch != sketch)
                && (loft.point_of(sketch).is_none()
                    || view.picked_regions.iter().all(|(s, _)| *s != sketch)) =>
        {
            points.push(LoftPoint { sketch, point });
            true
        }
        _ => false,
    });
    let mut regions: Vec<Uuid> = Vec::new();
    view.picked_regions.retain(|(sketch, _)| {
        let new = !regions.contains(sketch) && points.iter().all(|p| p.sketch != *sketch);
        if new {
            regions.push(*sketch);
        }
        new
    });
    loft::take_sections(loft, &regions, points);
}

/// Puts the gear on the pick it does not hold yet and drops the others.
pub(super) fn read_center(gear: &mut Gear, state: &mut ModelingViewportState) {
    let points = state.view.picked_points.iter().filter_map(|p| match p {
        PointPick::Sketch { sketch, point } => Some(GearCenter::Point {
            sketch: *sketch,
            point: *point,
        }),
        PointPick::Face { .. } | PointPick::Model { .. } => None,
    });
    let picks = state.view.selected.iter().filter_map(|p| match p.kind {
        SubshapeKind::Face => Some(GearCenter::Face(p.reference())),
        SubshapeKind::Edge => Some(GearCenter::Edge(p.reference())),
        SubshapeKind::Vertex => None,
    });
    let centers: Vec<GearCenter> = points.chain(picks).collect();
    let Some(center) = centers
        .iter()
        .find(|center| !gear::same_center(center, &gear.center))
        .or_else(|| centers.first())
        .cloned()
    else {
        return;
    };
    state.view.picked_points.retain(|p| {
        matches!((p, &center), (PointPick::Sketch { point: a, .. }, GearCenter::Point { point: b, .. }) if a == b)
    });
    state.view.selected.retain(
        |p| matches!(&center, GearCenter::Face(r) | GearCenter::Edge(r) if *r == p.reference()),
    );
    gear::take_center(gear, center);
}

/// The center of the circular `edge` of `model` as a pick, on `face` or a flat face the edge bounds.
pub(super) fn circle_center(
    model: &BuiltModel,
    steps: &[Step],
    edge: &TopoRef,
    face: Option<&TopoRef>,
) -> Option<PointPick> {
    let (seat, at) = model.circle_seat(edge)?;
    let face = face.unwrap_or(&seat);
    let round = match model.round_seat(edge, face, steps) {
        RoundSeat::SketchPoint { sketch, point } => {
            return Some(PointPick::Sketch { sketch, point })
        }
        RoundSeat::Edge => Some(Box::new(to_pick(edge, SubshapeKind::Edge))),
        RoundSeat::Place => None,
    };
    Some(PointPick::Face {
        face: Box::new(to_pick(face, SubshapeKind::Face)),
        at,
        round,
    })
}

/// Turns a round edge clicked last into what a hole at its center sits on. The view rounds that
/// center to what it draws, and a sketch point picked before is taken out like by a click on it.
pub(super) fn settle_round_pick(state: &mut ModelingViewportState, context: &ReadContext) {
    let points = &mut state.view.picked_points;
    let Some(PointPick::Face {
        face,
        at,
        round: Some(edge),
    }) = points.last().cloned()
    else {
        return;
    };
    points.pop();
    let center = (context.circle_center)(&edge.reference(), Some(&face.reference())).unwrap_or(
        PointPick::Face {
            face,
            at,
            round: None,
        },
    );
    if let Some(index) = points.iter().position(|p| *p == center) {
        points.remove(index);
    } else {
        points.push(center);
    }
}

/// Hole placement from the points picked: the latest face point alone, or the points of the latest pick's sketch.
pub(super) fn read_centers(
    hole: &mut Hole,
    state: &mut ModelingViewportState,
    context: &ReadContext,
) {
    settle_round_pick(state, context);
    let Some(last) = state.view.picked_points.last().cloned() else {
        hole::unplace(hole);
        return;
    };
    match last {
        PointPick::Sketch { sketch, .. } => {
            let has = |point: &Uuid| {
                solved_sketch(context, sketch)
                    .is_some_and(|s| s.points.iter().any(|(id, _)| id == point))
            };
            state.view.picked_points.retain(
                |p| matches!(p, PointPick::Sketch { sketch: s, point } if *s == sketch && has(point)),
            );
            let points = state.view.picked_points.iter().filter_map(|p| match p {
                PointPick::Sketch { point, .. } => Some(*point),
                PointPick::Face { .. } | PointPick::Model { .. } => None,
            });
            hole::take_sketch_points(hole, sketch, points.collect());
        }
        PointPick::Face { face, at, .. } if !face.planar => {
            let placed = context.model.place_on_cylinder(&face.reference(), at);
            let Some(placed) = placed.filter(|_| !hole.is_pocket()) else {
                // A face the hole doesn't fit on leaves the place picked before.
                state.view.picked_points.pop();
                return;
            };
            let kept = state.view.picked_points.len() - 1;
            state.view.picked_points.drain(..kept);
            hole::take_cylinder(hole, placed, context.rounding);
        }
        // Only the point fields of a Datum pick corners.
        PointPick::Model { .. } => state.view.picked_points.clear(),
        PointPick::Face { face, at, round } => {
            let (spot, edge) = (
                face.reference(),
                round.as_ref().map(|edge| edge.reference()),
            );
            state.view.picked_points = vec![PointPick::Face { face, at, round }];
            hole::take_face_spot(hole, spot, at, edge, context.model, context.rounding);
        }
    }
}

/// Places a face hole from the edges picked and drops those it takes none of.
pub(super) fn read_references(
    hole: &mut Hole,
    state: &mut ModelingViewportState,
    context: &ReadContext,
) {
    if !hole::takes_references(hole) {
        state.view.selected = Shared::default();
        return;
    }
    let edges = state.view.selected.iter();
    let edges = edges.filter(|p| p.kind == SubshapeKind::Edge);
    let edges = edges.map(SelectedPick::reference).collect();
    if hole::take_references(hole, edges, context.model, context.steps, context.rounding) {
        state.view.selected.retain(|p| {
            p.kind == SubshapeKind::Edge && hole.references.iter().any(|r| r.edge.name == p.name)
        });
    }
}

/// The picks showing a hole's centers: its face points, the first where the references hold it, or its sketch points.
pub(super) fn seed_centers<'a>(
    hole: &Hole,
    steps: &[Step],
    built: &dyn Fn() -> &'a BuiltModel,
) -> Vec<PointPick> {
    if let Some(points) = &hole.points {
        return points
            .points
            .iter()
            .map(|point| PointPick::Sketch {
                sketch: points.sketch,
                point: *point,
            })
            .collect();
    }
    if let Some(placed) = hole.on_cylinder() {
        return built()
            .cylinder_seat(placed)
            .map(|seat| PointPick::Face {
                face: Box::new(SelectedPick {
                    planar: false,
                    ..to_pick(&placed.face, SubshapeKind::Face)
                }),
                at: seat.point().into(),
                round: None,
            })
            .into_iter()
            .collect();
    }
    let SketchPlane::Face {
        reference,
        frame_hint,
    } = &hole.plane
    else {
        return vec![];
    };
    let built = built();
    let Some(frame) = built.face_frame(reference, frame_hint) else {
        return vec![];
    };
    let mut centers = hole.centers.clone();
    if let (Some(first), Some(center)) =
        (centers.first_mut(), built.hole_center(hole, &frame, steps))
    {
        *first = center;
    }
    let round = hole
        .followed()
        .map(|edge| Box::new(to_pick(edge, SubshapeKind::Edge)));
    let face = to_pick(reference, SubshapeKind::Face);
    centers
        .iter()
        .map(|c| {
            let at = frame.lift(*c);
            PointPick::Face {
                face: Box::new(face.clone()),
                at: [at.x(), at.y(), at.z()],
                round: round.clone(),
            }
        })
        .collect()
}

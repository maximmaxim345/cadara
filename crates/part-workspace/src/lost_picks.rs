//! Picks of a list field the model lost: a new pick takes the place of one, Remove drops them all.

use crate::params::DraftMessage;
use crate::selection::{pick_snapshot, PickField};
use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::operation::{
    chamfer::ChamferTarget, extrude::RegionSelection, fillet::FilletTarget, pattern::PatternSource,
    sweep::PathCurve, ModelingOperation,
};
use modeling_module::persistent_data::{BuiltModel, Step};
use modeling_module::session_data::Draft;
use modeling_module::step_error::{
    ChamferError, CombineError, ConvertError, DeleteFaceError, DraftFacesError, FilletError,
    FlangeError, HoleError, ListPick, LostPick, MoveFaceError, OffsetFaceError, PatternError,
    ProfileError, ScaleError, ShellError, SplitError, ThickenError, ThreadError, WalkError,
};
use modeling_module::topo::name::TopoRef;
use modeling_workspace::viewport::state::{ModelingViewportState, PointPick, SelectedPick};
use std::sync::Arc;
use uuid::Uuid;
use workspace::Read;

/// What a status line about lost picks offers, nothing when none is lost.
#[derive(Default)]
pub struct LostActions {
    pick_again: Option<Message>,
    remove: Option<Message>,
    /// Whether a new pick stands beside the lost ones, so only Remove helps.
    only_remove: bool,
}

impl LostActions {
    /// `line` with the actions, Pick again sending `repair` when no new pick replaces a lost one.
    pub fn offer(
        self,
        line: icara::StatusLine<'static, Message>,
        repair: Option<Message>,
    ) -> icara::StatusLine<'static, Message> {
        let again = self.pick_again.or(repair).filter(|_| !self.only_remove);
        line.action("Pick again", again)
            .action("Remove", self.remove)
    }
}

/// Whether both stand for the same pick, however each came to know it.
fn same(a: &ListPick, b: &ListPick) -> bool {
    match (a, b) {
        (ListPick::Subshape(a), ListPick::Subshape(b)) => {
            a.name == b.name && a.fingerprint == b.fingerprint
        }
        (ListPick::Region(a), ListPick::Region(b)) => a.key == b.key,
        _ => a == b,
    }
}

fn holds(list: &[ListPick], pick: &ListPick) -> bool {
    list.iter().any(|p| same(p, pick))
}

fn found<'l>(lost: &'l [LostPick], pick: &ListPick) -> Option<&'l LostPick> {
    lost.iter().find(|l| same(&l.pick, pick))
}

fn subshape(reference: &TopoRef) -> ListPick {
    ListPick::Subshape(Box::new(reference.clone()))
}

fn subshapes(picks: Vec<ListPick>) -> Vec<TopoRef> {
    picks
        .into_iter()
        .filter_map(|p| match p {
            ListPick::Subshape(reference) => Some(*reference),
            _ => None,
        })
        .collect()
}

fn ids(picks: Vec<ListPick>) -> Vec<Uuid> {
    picks
        .into_iter()
        .filter_map(|p| match p {
            ListPick::Step(id) | ListPick::SketchItem(id) => Some(id),
            _ => None,
        })
        .collect()
}

fn regions_of(operation: &ModelingOperation) -> Option<&RegionSelection> {
    match operation {
        ModelingOperation::Extrude(e) => Some(&e.regions),
        ModelingOperation::Revolve(r) => Some(&r.regions),
        ModelingOperation::Sweep(s) => Some(&s.regions),
        ModelingOperation::Coil(c) => c.profile.as_ref().map(|p| &p.regions),
        _ => None,
    }
}

const fn regions_of_mut(operation: &mut ModelingOperation) -> Option<&mut RegionSelection> {
    match operation {
        ModelingOperation::Extrude(e) => Some(&mut e.regions),
        ModelingOperation::Revolve(r) => Some(&mut r.regions),
        ModelingOperation::Sweep(s) => Some(&mut s.regions),
        ModelingOperation::Coil(c) => match &mut c.profile {
            Some(profile) => Some(&mut profile.regions),
            None => None,
        },
        _ => None,
    }
}

/// The faces of a step that picks a list of them.
const fn faces_mut(operation: &mut ModelingOperation) -> Option<&mut Vec<TopoRef>> {
    match operation {
        ModelingOperation::Shell(s) => Some(&mut s.faces),
        ModelingOperation::Draft(d) => Some(&mut d.faces),
        ModelingOperation::DeleteFace(d) => Some(&mut d.faces),
        ModelingOperation::OffsetFace(o) => Some(&mut o.faces),
        ModelingOperation::Thicken(t) => Some(&mut t.faces),
        ModelingOperation::MoveFace(m) => Some(&mut m.faces),
        ModelingOperation::Thread(t) => Some(&mut t.faces),
        _ => None,
    }
}

fn path_pick(curve: &PathCurve) -> ListPick {
    match curve {
        PathCurve::Sketch { curve, .. } => ListPick::SketchItem(*curve),
        PathCurve::Edge { reference, .. } => ListPick::Subshape(reference.clone()),
    }
}

impl PickField {
    /// Whether `error` says that a pick of its field is gone, not that the picks do not build.
    const fn says_lost(error: &WalkError) -> bool {
        matches!(
            error,
            WalkError::Fillet(FilletError::MissingTarget)
                | WalkError::FilletSet {
                    error: FilletError::MissingTarget,
                    ..
                }
                | WalkError::Chamfer(ChamferError::MissingTarget)
                | WalkError::Shell(ShellError::MissingFace)
                | WalkError::Draft(DraftFacesError::MissingFace)
                | WalkError::DeleteFace(DeleteFaceError::MissingFace)
                | WalkError::OffsetFace(OffsetFaceError::MissingFace)
                | WalkError::Thicken(ThickenError::MissingFace)
                | WalkError::MoveFace(MoveFaceError::MissingFace)
                | WalkError::Thread(ThreadError::MissingFace)
                | WalkError::Flange(FlangeError::MissingEdge)
                | WalkError::ConvertToSheet(ConvertError::MissingEdge)
                | WalkError::Split(SplitError::MissingBody)
                | WalkError::Scale(ScaleError::MissingBody)
                | WalkError::Pattern(
                    PatternError::MissingSource
                        | PatternError::DeletedSource
                        | PatternError::MissingBody
                )
                | WalkError::Combine(CombineError::MissingTool)
                | WalkError::Hole(HoleError::MissingPoint | HoleError::MissingEdge)
                | WalkError::Profile(
                    ProfileError::MissingFace
                        | ProfileError::MissingRegion(_)
                        | ProfileError::MissingSketch(_)
                        | ProfileError::MissingPath
                        | ProfileError::MissingPathEdges { .. }
                        | ProfileError::MissingGuide
                        | ProfileError::MissingCenterline
                )
        )
    }

    /// The picks a list field holds, none for a field taking one pick.
    fn entries(self, operation: &ModelingOperation) -> Vec<ListPick> {
        let steps = |ids: &[Uuid]| ids.iter().copied().map(ListPick::Step).collect();
        let items = |ids: &[Uuid]| ids.iter().copied().map(ListPick::SketchItem).collect();
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) if !e.faces.is_empty() => {
                e.faces.iter().map(subshape).collect()
            }
            (Self::Profiles, operation) => match regions_of(operation) {
                Some(RegionSelection::Regions(list)) => list
                    .iter()
                    .map(|r| ListPick::Region(Box::new(r.clone())))
                    .collect(),
                Some(RegionSelection::All) | None => Vec::new(),
            },
            (Self::Edges, ModelingOperation::Fillet(f)) => match &f.target {
                FilletTarget::Edges(edges) => edges.iter().map(subshape).collect(),
                FilletTarget::WholeBody | FilletTarget::Face(_) => Vec::new(),
            },
            (Self::Edges, ModelingOperation::Chamfer(c)) => {
                let ChamferTarget::Edges(edges) = &c.target;
                edges.iter().map(subshape).collect()
            }
            (Self::Edges, ModelingOperation::Flange(f)) => f.edges.iter().map(subshape).collect(),
            (Self::Edges, ModelingOperation::ConvertToSheet(c)) => {
                c.bends.iter().map(subshape).collect()
            }
            (Self::SetEdges(set), ModelingOperation::Fillet(f)) => f
                .set(set)
                .map_or_default(|set| set.edges.iter().map(subshape).collect()),
            (Self::Faces, operation) => faces_mut(&mut operation.clone())
                .map_or_default(|faces| faces.iter().map(subshape).collect()),
            (Self::Features, ModelingOperation::Pattern(p)) => steps(p.source_steps()),
            (Self::Bodies, ModelingOperation::Pattern(p)) => match p.source() {
                PatternSource::Bodies { bodies, .. } => {
                    bodies.iter().cloned().map(ListPick::Body).collect()
                }
                PatternSource::Features(_) => Vec::new(),
            },
            (Self::Bodies, ModelingOperation::Split(s)) => {
                s.bodies.iter().cloned().map(ListPick::Body).collect()
            }
            (Self::Bodies, ModelingOperation::Scale(s)) => {
                s.bodies.iter().cloned().map(ListPick::Body).collect()
            }
            (Self::Tools, ModelingOperation::Combine(c)) => {
                c.tools.iter().cloned().map(ListPick::Body).collect()
            }
            (Self::Path, ModelingOperation::Sweep(s)) if s.along.is_empty() => items(&s.path),
            (Self::Path, ModelingOperation::Sweep(s)) => s.along.iter().map(path_pick).collect(),
            (Self::GuideRail, ModelingOperation::Sweep(s)) => s
                .guide
                .as_ref()
                .map_or_else(Vec::new, |g| items(&g.rail.curves)),
            (Self::Centerline, ModelingOperation::Loft(l)) => items(&l.centerline.curves),
            (Self::Sections, ModelingOperation::Loft(l)) => steps(&l.sections),
            (Self::Centers, ModelingOperation::Hole(h)) => h
                .points
                .as_ref()
                .map_or_else(Vec::new, |p| items(&p.points)),
            (Self::References, ModelingOperation::Hole(h)) => {
                h.references.iter().map(|r| subshape(&r.edge)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Makes `picks` what the list field holds. Regions, reference edges and the curves of a path
    /// not all in one sketch are only dropped.
    fn set_entries(self, operation: &mut ModelingOperation, picks: Vec<ListPick>) {
        let bodies = |picks: Vec<ListPick>| {
            picks
                .into_iter()
                .filter_map(|p| match p {
                    ListPick::Body(id) => Some(id),
                    _ => None,
                })
                .collect()
        };
        match (self, operation) {
            (Self::Profiles, ModelingOperation::Extrude(e)) if !e.faces.is_empty() => {
                e.faces = subshapes(picks);
            }
            (Self::Profiles, operation) => {
                if let Some(RegionSelection::Regions(list)) = regions_of_mut(operation) {
                    list.retain(|r| holds(&picks, &ListPick::Region(Box::new(r.clone()))));
                }
            }
            (Self::Edges, ModelingOperation::Fillet(f)) => {
                f.target = FilletTarget::Edges(subshapes(picks));
            }
            (Self::Edges, ModelingOperation::Chamfer(c)) => {
                c.target = ChamferTarget::Edges(subshapes(picks));
            }
            (Self::Edges, ModelingOperation::Flange(f)) => f.edges = subshapes(picks),
            (Self::Edges, ModelingOperation::ConvertToSheet(c)) => c.bends = subshapes(picks),
            (Self::SetEdges(id), ModelingOperation::Fillet(f)) => {
                if let Some(set) = f.more_sets.iter_mut().find(|set| set.id == id) {
                    set.edges = subshapes(picks);
                }
            }
            (Self::Faces, operation) => {
                if let Some(faces) = faces_mut(operation) {
                    *faces = subshapes(picks);
                }
            }
            (Self::Features, ModelingOperation::Pattern(p)) => {
                *p.source_mut() = PatternSource::Features(ids(picks));
            }
            (Self::Bodies, ModelingOperation::Pattern(p)) => {
                if let PatternSource::Bodies { bodies: held, .. } = p.source_mut() {
                    *held = bodies(picks);
                }
            }
            (Self::Bodies, ModelingOperation::Split(s)) => s.bodies = bodies(picks),
            (Self::Bodies, ModelingOperation::Scale(s)) => s.bodies = bodies(picks),
            (Self::Tools, ModelingOperation::Combine(c)) => c.tools = bodies(picks),
            (Self::Path, ModelingOperation::Sweep(s)) if s.along.is_empty() => s.path = ids(picks),
            (Self::Path, ModelingOperation::Sweep(s)) => {
                let mut curves = s.along.clone();
                curves.retain(|curve| holds(&picks, &path_pick(curve)));
                s.set_path_curves(curves);
            }
            (Self::GuideRail, ModelingOperation::Sweep(s)) => {
                if let Some(guide) = &mut s.guide {
                    guide.rail.curves = ids(picks);
                }
            }
            (Self::Centerline, ModelingOperation::Loft(l)) => l.centerline.curves = ids(picks),
            (Self::Sections, ModelingOperation::Loft(l)) => {
                l.sections = ids(picks);
                l.points.retain(|p| l.sections.contains(&p.sketch));
            }
            (Self::Centers, ModelingOperation::Hole(h)) => {
                if let Some(points) = &mut h.points {
                    points.points = ids(picks);
                }
            }
            (Self::References, ModelingOperation::Hole(h)) => {
                h.references.retain(|r| holds(&picks, &subshape(&r.edge)));
            }
            _ => {}
        }
    }

    /// Whether a click adds one pick to the list `before` and `after` both hold.
    fn adds_one_by_one(self, before: &ModelingOperation, after: &ModelingOperation) -> bool {
        match (self, before, after) {
            (
                Self::Edges
                | Self::SetEdges(_)
                | Self::Faces
                | Self::Features
                | Self::Bodies
                | Self::Tools
                | Self::Sections,
                ..,
            ) => true,
            (Self::Profiles, ModelingOperation::Extrude(b), ModelingOperation::Extrude(a)) => {
                !b.faces.is_empty() && !a.faces.is_empty()
            }
            (Self::Path, ModelingOperation::Sweep(b), ModelingOperation::Sweep(a)) => {
                !a.chain
                    && b.along.is_empty()
                    && a.along.is_empty()
                    && b.path_sketch == a.path_sketch
            }
            (Self::GuideRail, ModelingOperation::Sweep(b), ModelingOperation::Sweep(a)) => {
                let rail = |s: &modeling_module::operation::sweep::Sweep| {
                    s.guide.as_ref().map(|g| g.rail.sketch)
                };
                !a.chain && rail(b) == rail(a)
            }
            _ => false,
        }
    }

    /// Puts each pick `operation` holds and `before` did not in the place of a `lost` one, and
    /// keeps the lost picks left over and the `unshown` ones, which the view doesn't show as picked.
    pub(crate) fn fill_lost_places(
        self,
        before: &ModelingOperation,
        operation: &mut ModelingOperation,
        lost: &[LostPick],
        unshown: &[ListPick],
    ) {
        if (lost.is_empty() && unshown.is_empty()) || !self.adds_one_by_one(before, operation) {
            return;
        }
        let held = self.entries(before);
        let (kept, new): (Vec<_>, Vec<_>) = self
            .entries(operation)
            .into_iter()
            .partition(|pick| holds(&held, pick));
        let mut new = new.into_iter();
        let mut filled = Vec::new();
        for pick in held {
            match found(lost, &pick) {
                // Unsuppressing its step brings the pick back, so nothing takes its place.
                Some(gone) if gone.suppressed => filled.push(pick),
                Some(_) => filled.push(new.next().unwrap_or(pick)),
                None if holds(&kept, &pick) || holds(unshown, &pick) => filled.push(pick),
                None => {}
            }
        }
        filled.extend(new);
        self.set_entries(operation, filled);
    }

    /// Takes the `lost` picks `operation` no longer holds out of the picks of `state`, which
    /// still shows them while the mesh of the model that lost them is made.
    pub(crate) fn unshow_replaced(
        self,
        operation: &ModelingOperation,
        state: &mut ModelingViewportState,
        lost: &[LostPick],
    ) {
        if lost.is_empty() {
            return;
        }
        let entries = self.entries(operation);
        unshow(state, |pick| {
            found(lost, pick).is_some() && !holds(&entries, pick)
        });
    }

    /// Drops the `lost` picks of the field.
    fn drop_lost(self, operation: &mut ModelingOperation, lost: &[LostPick]) {
        let mut picks = self.entries(operation);
        picks.retain(|pick| found(lost, pick).is_none());
        self.set_entries(operation, picks);
        if let ModelingOperation::Chamfer(c) = operation {
            let ChamferTarget::Edges(edges) = &c.target;
            if let Some(uneven) = &mut c.uneven {
                uneven.sides.retain(|side| edges.contains(&side.edge));
            }
        }
    }

    /// One pick of the field, as a notice names it.
    const fn one_pick(self, operation: &ModelingOperation) -> &'static str {
        match self {
            Self::Edges | Self::SetEdges(_) | Self::References | Self::SecondAxis => "an edge",
            Self::Features => "a step",
            Self::Path | Self::GuideRail | Self::Centerline | Self::Curve => "a curve",
            Self::Sections => "a sketch",
            Self::Centers | Self::Points | Self::Point => "a point",
            Self::Center => "a flat face, a round edge or a point",
            Self::Vertex => "a vertex",
            Self::Bodies | Self::MoveBody | Self::Target | Self::Tools => "a body",
            Self::Profiles => match operation {
                ModelingOperation::Extrude(e) if !e.faces.is_empty() => "a face",
                _ => "a region",
            },
            Self::Faces
            | Self::Face
            | Self::Splitter
            | Self::EndFace
            | Self::Plane
            | Self::SecondPlane
            | Self::Axis
            | Self::Cylinder
            | Self::AlignFrom
            | Self::AlignTo
            | Self::Rim => "a face",
        }
    }
}

/// Takes the picks that are `gone` out of the view's picks.
fn unshow(state: &mut ModelingViewportState, gone: impl Fn(&ListPick) -> bool) {
    let held = |p: &SelectedPick| !gone(&subshape(&p.reference()));
    if !state.view.selected.iter().all(held) {
        state.view.selected.retain(held);
    }
    state
        .view
        .picked_curves
        .retain(|(_, curve)| !gone(&ListPick::SketchItem(*curve)));
    // A Loft holds a section as its sketch.
    state.view.picked_points.retain(
        |pick| !matches!(pick, PointPick::Sketch { sketch, .. } if gone(&ListPick::Step(*sketch))),
    );
    state
        .view
        .picked_regions
        .retain(|(sketch, _)| !gone(&ListPick::Step(*sketch)));
}

/// Puts the ids the bodies `operation` of `draft` holds have in `model` in place of older ones, as
/// clicks give them. A lost body keeps the id its step lost it under.
pub fn hold_found_ids(operation: &mut ModelingOperation, model: &BuiltModel, draft: &Draft) {
    let lost = lost_in(model, draft.item.id);
    operation.replace_bodies(|id| {
        if found(&lost, &ListPick::Body(id.clone())).is_some() {
            return None;
        }
        let body = model.picked_body(id, &draft.item.piece_marks)?;
        Some(body.id.clone())
    });
}

/// The picks of `step` that `model` lost.
fn lost_in(model: &BuiltModel, step: Uuid) -> Vec<LostPick> {
    model
        .lost_picks
        .iter()
        .filter(|l| l.step == step)
        .cloned()
        .collect()
}

impl PartWorkspace {
    /// The picks of `step` lost in the model built last, which the view may not have drawn yet.
    pub(crate) fn lost_picks(&self, cx: &ViewCx<'_>, step: Uuid) -> Vec<LostPick> {
        self.shown_ready(cx).map_or_else(
            || lost_in(&Self::model_in_view(cx), step),
            |shown| lost_in(shown.model(), step),
        )
    }

    /// What a line about `error` of the drafted `step` offers for the picks it lost.
    pub(crate) fn lost_actions(cx: &ViewCx<'_>, error: &WalkError, step: &Step) -> LostActions {
        let field = PickField::failed(error, &step.operation)
            .filter(|_| PickField::says_lost(error) && Self::drafting(cx, step.id));
        let Some(field) = field else {
            return LostActions::default();
        };
        let lost = lost_in(&Self::model_in_view(cx), step.id);
        let entries = field.entries(&step.operation);
        let gone: Vec<&LostPick> = entries.iter().filter_map(|p| found(&lost, p)).collect();
        let region = |l: &&LostPick| matches!(l.pick, ListPick::Region(_));
        // Without a pick left the field's own clear does the same.
        let others = !gone.is_empty() && gone.len() < entries.len();
        LostActions {
            pick_again: gone
                .iter()
                .any(|l| !l.suppressed && !region(l))
                .then_some(Message::Draft(DraftMessage::PickAgain(field))),
            remove: others.then_some(Message::Draft(DraftMessage::RemoveLost(field))),
            only_remove: others && gone.iter().all(region),
        }
    }

    /// Picks into `field`, saying what a click does when it takes the place of a lost pick.
    pub(crate) fn pick_again(&mut self, cx: &mut Cx<'_>, field: PickField) {
        let Some((step, operation)) =
            Self::draft(&cx.read()).map(|draft| (draft.item.id, draft.item.operation.clone()))
        else {
            return;
        };
        if self.active_field != Some(field) {
            self.activate_field(cx, field);
        }
        self.picks_again = true;
        let lost = lost_in(&Self::model_in_view(&cx.read()), step);
        if !(field.entries(&operation).iter()).any(|pick| found(&lost, pick).is_some()) {
            return;
        }
        let pick = field.one_pick(&operation);
        self.notify(format!("Pick {pick} in the view to use it instead."));
    }

    /// Drops the lost picks of `field` from the draft as one undo step.
    pub(crate) fn remove_lost(&mut self, cx: &mut Cx<'_>, field: PickField) {
        let Some(step) = Self::draft(&cx.read()).map(|draft| draft.item.id) else {
            return;
        };
        let lost = lost_in(&Self::model_in_view(&cx.read()), step);
        let picked_on = self.edges_picked_on(&cx.read());
        self.edit_draft(cx, |op| {
            let before = op.clone();
            field.drop_lost(op, &lost);
            crate::fillet_sets::follow_picks(op, &before, field, picked_on.as_deref());
        });
        if self.active_field == Some(field) {
            self.activate_field(cx, field);
        }
    }

    /// Shows what the active list field holds again once the view draws another model, whose
    /// faces, bodies and curves can be other ones. Lost picks stay out of the view's picks, so a
    /// click on what is left of one picks it rather than unpicking the lost one.
    pub(crate) fn reshow_held_picks(&mut self, cx: &Cx<'_>) {
        let picking = self
            .active_field
            .filter(|field| field.holds_list())
            .zip(Self::draft(&cx.read()).cloned());
        let Some((field, draft)) = picking else {
            self.unshown_picks.clear();
            self.picks_shown_in = None;
            return;
        };
        let model = Self::model_in_view(&cx.read());
        let shown = self.picks_shown_in.as_ref();
        // A click just made is in the field by the next refresh.
        if self.seed_on_land
            || shown.is_some_and(|shown| Arc::ptr_eq(shown, &model))
            || !self.all_picks_read(&cx.read())
        {
            return;
        }
        let entries = field.entries(&draft.item.operation);
        let mut lost = lost_in(&model, draft.item.id);
        lost.retain(|l| holds(&entries, &l.pick));
        let mut unshown = self.unshown(&cx.read(), field, &draft);
        if unshown.iter().any(|pick| found(&lost, pick).is_none()) {
            self.show_picks(&cx.read(), field, &draft.item);
            unshown = self.unshown(&cx.read(), field, &draft);
        }
        self.read_picks =
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    unshow(s, |pick| found(&lost, pick).is_some());
                    pick_snapshot(s)
                });
        unshown.retain(|pick| found(&lost, pick).is_none());
        unshown.extend(lost.into_iter().map(|l| l.pick));
        self.unshown_picks = unshown;
        self.picks_shown_in = Some(model);
    }

    /// The picks `field` of `draft` holds that the picks in the view don't stand for, a body under
    /// the id its mark finds it under.
    fn unshown(&self, cx: &ViewCx<'_>, field: PickField, draft: &Draft) -> Vec<ListPick> {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return Vec::new();
        };
        let mut state = (*state).clone();
        let mut operation = draft.item.operation.clone();
        let built = self.model_picked_on(cx, field);
        hold_found_ids(&mut operation, &built, draft);
        let mut held = field.entries(&operation);
        self.read_picks_into(cx, field, draft, &mut operation, &mut state);
        let shown = field.entries(&operation);
        held.retain(|pick| !holds(&shown, pick));
        held
    }

    /// Whether the active field holds every pick made in the view.
    fn all_picks_read(&self, cx: &ViewCx<'_>) -> bool {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_none_or(|s| self.read_picks.as_ref() == Some(&pick_snapshot(&s)))
    }
}

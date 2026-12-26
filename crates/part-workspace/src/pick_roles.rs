//! What the picks of a step are to it, where two of its fields differ in that (`docs/specs/picking.md`, "How picks look").

use crate::align::{align_of, to_plane};
use crate::selection::{chain_picks, seed_regions, to_pick, PickField};
use crate::{PartWorkspace, ViewCx};
use modeling_module::body::BodyId;
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::move_body::{Align, AlignPick, AlignTo};
use modeling_module::operation::scale::Scale;
use modeling_module::operation::sketch::SketchPlane;
use modeling_module::operation::split::{Split, SplitTool};
use modeling_module::operation::sweep::{PathCurve, Sweep};
use modeling_module::operation::ModelingOperation;
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::state::{ModelingViewportState, PickRole, SnapPick, StepPicks};

impl PickField {
    /// What the picks of the field are to `operation`, `None` where no other field holds picks of
    /// the other role.
    const fn role(self, operation: &ModelingOperation) -> Option<PickRole> {
        match (self, operation) {
            (Self::Target, ModelingOperation::Combine(_))
            | (Self::Splitter, ModelingOperation::Split(_))
            | (Self::AlignTo, ModelingOperation::Move(_))
            | (Self::Path | Self::GuideRail, ModelingOperation::Sweep(_)) => Some(PickRole::Kept),
            (Self::Tools, ModelingOperation::Combine(_))
            | (Self::Bodies, ModelingOperation::Split(_))
            | (Self::AlignFrom, ModelingOperation::Move(_))
            | (Self::Profiles, ModelingOperation::Sweep(_)) => Some(PickRole::Picked),
            (Self::MoveBody, ModelingOperation::Move(m)) if m.align.is_some() => {
                Some(PickRole::Picked)
            }
            _ => None,
        }
    }

    /// The dot in the field in the color its picks have in the view.
    pub(crate) fn mark(self, operation: &ModelingOperation) -> Option<icara::PickMark> {
        self.role(operation).map(|role| match role {
            PickRole::Picked => icara::PickMark {
                color: icara::theme::PICKED,
                filled: true,
            },
            PickRole::Kept => icara::PickMark {
                color: icara::theme::ACCENT,
                filled: false,
            },
        })
    }
}

fn picked_whole<'a>(bodies: impl IntoIterator<Item = &'a BodyId>) -> Vec<(BodyId, PickRole)> {
    (bodies.into_iter())
        .map(|body| (body.clone(), PickRole::Picked))
        .collect()
}

impl PartWorkspace {
    /// The bodies the open step holds with what each is to it, while a field picks that takes
    /// bodies or something a body is told apart from. Without one the preview shows, whose colors
    /// a tint would cover.
    pub(crate) fn step_bodies(&self, cx: &ViewCx<'_>) -> Vec<(BodyId, PickRole)> {
        let Some(draft) = Self::draft(cx) else {
            return Vec::new();
        };
        let operation = &draft.item.operation;
        let lit = self.active_field.is_some_and(|field| {
            field.picks_bodies() || field.picks_snaps() || field == PickField::Splitter
        });
        if !lit {
            return Vec::new();
        }
        match operation {
            ModelingOperation::Combine(c) => {
                let kept = c.target.iter().map(|body| (body.clone(), PickRole::Kept));
                kept.chain(picked_whole(&c.tools)).collect()
            }
            ModelingOperation::Split(Split { bodies, .. })
            | ModelingOperation::Scale(Scale { bodies, .. }) => picked_whole(bodies),
            operation => picked_whole(operation.bodies()),
        }
    }

    /// What From and To of an Align, the cutter of a Split or the profile and path of a Sweep
    /// hold, while a field picks. The path of a Sweep shows without one too.
    pub(crate) fn step_picks(&self, cx: &ViewCx<'_>) -> StepPicks {
        let Some(draft) = Self::draft(cx).filter(|_| Self::session(cx).active_sketch.is_none())
        else {
            return StepPicks::default();
        };
        let picking = self.active_field.is_some();
        match &draft.item.operation {
            ModelingOperation::Split(split) if picking => cutter(split),
            ModelingOperation::Sweep(sweep) => {
                let mut picks = followed(sweep);
                if let RegionSelection::Regions(list) = &sweep.regions {
                    let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
                    picks.regions = state.filter(|_| picking).map_or_else(Vec::new, |state| {
                        let steps = Self::steps(cx);
                        seed_regions(&state, sweep.profile_sketch, list, &steps, &**cx.view)
                    });
                }
                picks
            }
            operation => align_of(operation)
                .filter(|_| picking)
                .map_or_else(StepPicks::default, |align| Self::aligned(cx, align)),
        }
    }

    fn aligned(cx: &ViewCx<'_>, align: &Align) -> StepPicks {
        let model = Self::model_in_view(cx);
        let shown = |pick, role| Some((SnapPick::of_align(pick, &model)?.pick, role));
        let to = to_snap(align).and_then(|to| shown(to, PickRole::Kept));
        let from = (align.from.as_ref()).and_then(|from| shown(from, PickRole::Picked));
        StepPicks {
            on_model: to.into_iter().chain(from).collect(),
            plane: to_plane(align).and_then(candidate),
            ..StepPicks::default()
        }
    }

    /// Where From and To of the open Align lie while a field picks.
    pub(crate) fn align_points(&self, cx: &ViewCx<'_>, align: &Align) -> Vec<glam::Vec3> {
        if self.active_field.is_none() {
            return Vec::new();
        }
        let model = Self::model_in_view(cx);
        (align.from.iter().chain(to_snap(align)))
            .filter_map(|pick| Some(SnapPick::of_align(pick, &model)?.point.at))
            .collect()
    }
}

fn to_snap(align: &Align) -> Option<&AlignPick> {
    match &align.to {
        Some(AlignTo::Snap(to)) => Some(to),
        _ => None,
    }
}

fn cutter(split: &Split) -> StepPicks {
    let mut picks = StepPicks::default();
    match &split.tool {
        Some(SplitTool::Face(face)) => {
            picks.on_model = vec![(to_pick(face, SubshapeKind::Face), PickRole::Kept)];
        }
        Some(SplitTool::World(plane)) => picks.plane = Some(PlaneCandidate::World(*plane)),
        Some(SplitTool::Datum(id)) => picks.plane = Some(PlaneCandidate::Datum(*id)),
        None => {}
    }
    picks
}

/// The path and the guide rail of `sweep`.
fn followed(sweep: &Sweep) -> StepPicks {
    let mut picks = StepPicks::default();
    for curve in sweep.path_curves() {
        match curve {
            PathCurve::Sketch { sketch, curve } => picks.curves.push((sketch, curve)),
            PathCurve::Edge { reference, .. } => {
                let edge = to_pick(&reference, SubshapeKind::Edge);
                picks.on_model.push((edge, PickRole::Kept));
            }
        }
    }
    let rail = sweep.guide.iter();
    picks
        .curves
        .extend(rail.flat_map(|guide| chain_picks(&guide.rail)));
    picks
}

const fn candidate(plane: &SketchPlane) -> Option<PlaneCandidate> {
    match plane {
        SketchPlane::World(plane) => Some(PlaneCandidate::World(*plane)),
        SketchPlane::Datum(id) => Some(PlaneCandidate::Datum(*id)),
        SketchPlane::Face { .. } | SketchPlane::Offset { .. } => None,
    }
}

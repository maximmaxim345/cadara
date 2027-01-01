//! Which steps build on which: the references between steps of the timeline.

use crate::body::{replace_ids, BodyId};
use crate::operation::chamfer::ChamferTarget;
use crate::operation::coil::{Coil, CoilSection};
use crate::operation::contour_flange::ContourFlange;
use crate::operation::datum::{DatumKind, DatumPlane};
use crate::operation::datum_axis::DatumAxis;
use crate::operation::datum_point::DatumPoint;
use crate::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use crate::operation::fillet::{Fillet, FilletTarget};
use crate::operation::gear::{Gear, GearCenter};
use crate::operation::hole::Hole;
use crate::operation::lid::Lid;
use crate::operation::loft::Loft;
use crate::operation::move_body::{AlignTo, MoveBody};
use crate::operation::pattern::{AxisRef, Pattern, PatternSource};
use crate::operation::point::PointRef;
use crate::operation::scale::ScaleCenter;
use crate::operation::sketch::{SketchEntity, SketchPlane};
use crate::operation::split::SplitTool;
use crate::operation::sweep::{PathCurve, Sweep};
use crate::operation::ModelingOperation;
use crate::persistent_data::{PersistentData, Step};
use crate::step_error::{
    AxisError, ChamferError, CoilError, CombineError, ConvertError, DatumError, DeleteFaceError,
    DraftFacesError, ExtentError, FilletError, FlangeError, GearError, HoleError, LidError,
    MoveError, MoveFaceError, OffsetFaceError, PatternError, PickedEdge, PlaneError, PointError,
    ProfileError, ScaleError, ShellError, SketchError, SplitError, ThickenError, ThreadError,
    WalkError,
};
use crate::topo::name::{NameTag, RefSelector, SubshapeKind, TopoName, TopoRef};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use uuid::Uuid;

/// For each fillet and chamfer of `steps`, the edge references of the steps after it, suppressed
/// ones too, that name an edge it picks. A piece of that edge stays with the later step.
pub fn later_picks(steps: &[Step]) -> HashMap<Uuid, Vec<TopoRef>> {
    let edges: Vec<Vec<&TopoRef>> = steps
        .iter()
        .map(|step| {
            let mut refs = step.operation.topo_references();
            refs.retain(|r| r.name.kind == SubshapeKind::Edge);
            refs
        })
        .collect();
    let mut naming: HashMap<&TopoName, Vec<(usize, &TopoRef)>> = HashMap::new();
    for (index, refs) in edges.iter().enumerate() {
        for r in refs {
            naming.entry(r.name.uncut()).or_default().push((index, r));
        }
    }
    let picks_edges = |step: &Step| {
        matches!(
            step.operation,
            ModelingOperation::Fillet(_) | ModelingOperation::Chamfer(_)
        )
    };
    let mut later = HashMap::new();
    for (index, step) in steps.iter().enumerate().filter(|(_, s)| picks_edges(s)) {
        let picks: Vec<TopoRef> = edges[index]
            .iter()
            .flat_map(|r| &naming[r.name.uncut()])
            .filter(|(at, _)| *at > index)
            .map(|(_, r)| (*r).clone())
            .collect();
        if !picks.is_empty() {
            later.insert(step.id, picks);
        }
    }
    later
}

/// The steps of `steps` whose tool the copies of a pattern may cut with, and which measure the body to make it.
/// Suppressed patterns count, since a draft may apply one.
pub fn patterned_reaches(steps: &[Step]) -> HashSet<Uuid> {
    let mut found = HashSet::new();
    for step in steps {
        let ModelingOperation::Pattern(pattern) = &step.operation else {
            continue;
        };
        let sources = pattern.source_steps();
        let is_source = |step: &Step| sources.contains(&step.id);
        let first = steps.iter().position(is_source);
        let last = steps.iter().rposition(is_source);
        // The copies cut with the tools of the steps in between too.
        if let Some((first, last)) = first.zip(last) {
            let measuring = steps[first..=last].iter().filter(|step| {
                matches!(
                    &step.operation,
                    ModelingOperation::Extrude(Extrude { extent, .. })
                        | ModelingOperation::Hole(Hole { extent, .. })
                        if extent.measures_body()
                )
            });
            found.extend(measuring.map(|step| step.id));
        }
    }
    found
}

/// For each step picking pieces, the steps named by their faces that still follow it.
/// A cut moved past the pick does not mean the piece has rejoined its body.
pub fn later_marks(steps: &[Step]) -> HashMap<Uuid, Vec<Uuid>> {
    let mut marked = HashMap::new();
    let Some(first) = steps.iter().position(|step| !step.piece_marks.is_empty()) else {
        return marked;
    };
    let mut later = HashSet::new();
    for step in steps[first..].iter().rev() {
        let ids: Vec<_> = step
            .piece_marks
            .iter()
            .flat_map(|mark| &mark.faces)
            .map(|face| face.step)
            .filter(|id| later.contains(id))
            .collect();
        if !ids.is_empty() {
            marked.insert(step.id, ids);
        }
        later.insert(step.id);
    }
    marked
}

impl ModelingOperation {
    /// Steps this operation references directly, possibly with repeats.
    #[must_use]
    pub fn referenced_steps(&self) -> Vec<Uuid> {
        let refs = self.references();
        refs.steps
            .into_iter()
            .chain(refs.topo.iter().map(|r| r.name.step))
            .collect()
    }

    /// Sketches whose regions or curves this operation builds geometry from.
    #[must_use]
    pub fn consumed_sketches(&self) -> Vec<Uuid> {
        match self {
            Self::Extrude(extrude) if extrude.faces.is_empty() => vec![extrude.sketch_id],
            Self::Revolve(revolve) => vec![revolve.sketch_id],
            Self::Sweep(sweep) => sweep_sketches(sweep),
            Self::Loft(loft) => loft_sketches(loft),
            Self::Hole(hole) => hole.points.iter().map(|p| p.sketch).collect(),
            Self::Coil(coil) => coil_sketch(coil).into_iter().collect(),
            // A cleared curve keeps its sketch in view to pick another one.
            Self::Rib(rib) if !rib.curve.sketch.is_nil() => vec![rib.curve.sketch],
            Self::ContourFlange(flange) => flange_sketch(flange).into_iter().collect(),
            Self::Sketch(_)
            | Self::Extrude(_)
            | Self::Fillet(_)
            | Self::Chamfer(_)
            | Self::Datum(_)
            | Self::Shell(_)
            | Self::Pattern(_)
            | Self::Move(_)
            | Self::ReferenceImage(_)
            | Self::Import(_)
            | Self::Combine(_)
            | Self::Split(_)
            | Self::Gear(_)
            | Self::Rib(_)
            | Self::Draft(_)
            | Self::DeleteFace(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Thicken(_)
            | Self::Lid(_)
            | Self::Flange(_)
            | Self::ConvertToSheet(_)
            | Self::Scale(_)
            | Self::Thread(_) => vec![],
        }
    }

    /// Sketches this operation reads: the ones it builds from and the sketch of a point it sits on or a line it turns about or moves along.
    #[must_use]
    pub fn read_sketches(&self) -> Vec<Uuid> {
        let axis = match self {
            Self::Revolve(revolve) => revolve.axis.as_ref(),
            Self::Datum(datum) => datum.kind.line(),
            Self::MoveFace(m) => m.axis.as_ref(),
            Self::Coil(coil) => coil.axis.as_ref(),
            Self::Pattern(
                Pattern::Linear {
                    direction: axis, ..
                }
                | Pattern::Circular { axis, .. },
            ) => Some(axis),
            Self::Pattern(Pattern::Mirror { .. })
            | Self::Sketch(_)
            | Self::Extrude(_)
            | Self::Fillet(_)
            | Self::Chamfer(_)
            | Self::Hole(_)
            | Self::Shell(_)
            | Self::Sweep(_)
            | Self::Loft(_)
            | Self::Move(_)
            | Self::ReferenceImage(_)
            | Self::Import(_)
            | Self::Combine(_)
            | Self::Split(_)
            | Self::Gear(_)
            | Self::Rib(_)
            | Self::Draft(_)
            | Self::DeleteFace(_)
            | Self::OffsetFace(_)
            | Self::Thicken(_)
            | Self::Lid(_)
            | Self::ContourFlange(_)
            | Self::Flange(_)
            | Self::ConvertToSheet(_)
            | Self::Scale(_)
            | Self::Thread(_) => None,
        };
        let mut sketches = self.consumed_sketches();
        if let Some(AxisRef::SketchLine { sketch, .. }) = axis.map(|axis| &axis.reference) {
            sketches.push(*sketch);
        }
        // A gear only sits on its point, so the sketch stays shown for a second gear and the bore.
        if let Self::Gear(Gear {
            center: GearCenter::Point { sketch, .. },
            ..
        }) = self
        {
            sketches.push(*sketch);
        }
        if let Self::Pattern(pattern) = self {
            if let Some(AxisRef::SketchLine { sketch, .. }) =
                pattern.second().map(|second| &second.direction.reference)
            {
                sketches.push(*sketch);
            }
        }
        if let Self::Datum(datum) = self {
            if let Some(AxisRef::SketchLine { sketch, .. }) =
                datum.kind.second_line().map(|line| &line.reference)
            {
                sketches.push(*sketch);
            }
            sketches.extend(datum.kind.points().iter().filter_map(|point| match point {
                PointRef::SketchPoint { sketch, .. } => Some(*sketch),
                _ => None,
            }));
        }
        sketches
    }

    /// The picks on this document's topology.
    pub(crate) fn topo_references(&self) -> Vec<&TopoRef> {
        self.references().topo
    }

    #[allow(clippy::too_many_lines, reason = "one arm per kind of step")]
    fn references(&self) -> Refs<'_> {
        let mut refs = Refs::default();
        match self {
            Self::Sketch(sketch) => {
                plane_refs(&sketch.plane, &mut refs);
                for (_, entity) in &sketch.entities {
                    if let SketchEntity::Projected { reference } = entity {
                        topo_refs(reference, &mut refs);
                    }
                }
            }
            Self::Extrude(extrude) => {
                refs.steps = self.consumed_sketches();
                extent_refs(&extrude.extent, &mut refs);
                for face in &extrude.faces {
                    topo_refs(face, &mut refs);
                }
            }
            Self::Fillet(fillet) => {
                if let FilletTarget::Face(face) = &fillet.target {
                    topo_refs(face, &mut refs);
                }
                for edge in fillet.edges() {
                    topo_refs(edge, &mut refs);
                }
                // The walk weighs these against each other and warns by itself.
                let ends = fillet.ends().flat_map(|end| end.start.references());
                refs.steps.extend(ends.map(|r| r.name.step));
            }
            Self::Flange(flange) => {
                for edge in &flange.edges {
                    topo_refs(edge, &mut refs);
                }
            }
            Self::ConvertToSheet(convert) => {
                for pick in convert.face.iter().chain(&convert.bends) {
                    topo_refs(pick, &mut refs);
                }
            }
            Self::Chamfer(chamfer) => {
                let ChamferTarget::Edges(edges) = &chamfer.target;
                for reference in edges.iter().chain(chamfer.sides().iter().map(|s| &s.face)) {
                    topo_refs(reference, &mut refs);
                }
            }
            Self::Datum(datum) => datum_refs(datum, &mut refs),
            Self::ReferenceImage(image) => plane_refs(&image.plane, &mut refs),
            Self::Hole(hole) => hole_refs(hole, &mut refs),
            Self::Shell(shell) => {
                for face in &shell.faces {
                    topo_refs(face, &mut refs);
                }
            }
            Self::Revolve(revolve) => {
                refs.steps.push(revolve.sketch_id);
                if let Some(axis) = &revolve.axis {
                    axis_refs(&axis.reference, &mut refs);
                }
            }
            Self::Sweep(sweep) => {
                refs.steps = self.consumed_sketches();
                for curve in &sweep.along {
                    if let PathCurve::Edge { reference, .. } = curve {
                        topo_refs(reference, &mut refs);
                    }
                }
            }
            Self::Loft(_) | Self::Rib(_) | Self::ContourFlange(_) => {
                refs.steps = self.consumed_sketches();
            }
            Self::Pattern(pattern) => {
                match pattern.source() {
                    PatternSource::Features(steps) => refs.steps.extend(steps),
                    PatternSource::Bodies { bodies, .. } => {
                        refs.steps.extend(bodies.iter().map(|body| body.step));
                    }
                }
                match pattern {
                    Pattern::Mirror { plane, .. } => plane_refs(plane, &mut refs),
                    Pattern::Linear {
                        direction: axis, ..
                    }
                    | Pattern::Circular { axis, .. } => axis_refs(&axis.reference, &mut refs),
                }
                if let Some(second) = pattern.second() {
                    axis_refs(&second.direction.reference, &mut refs);
                }
            }
            Self::Lid(lid) => {
                if let Some(rim) = &lid.rim {
                    topo_refs(rim, &mut refs);
                }
            }
            Self::Import(_) => {}
            Self::Move(m) => move_refs(m, &mut refs),
            Self::Combine(c) => refs
                .steps
                .extend(c.target.iter().chain(&c.tools).map(|body| body.step)),
            Self::Coil(coil) => {
                refs.steps.extend(coil_sketch(coil));
                if let Some(axis) = &coil.axis {
                    axis_refs(&axis.reference, &mut refs);
                }
            }
            Self::Split(split) => {
                refs.steps.extend(split.bodies.iter().map(|body| body.step));
                match &split.tool {
                    Some(SplitTool::Datum(id)) => refs.steps.push(*id),
                    Some(SplitTool::Face(face)) => topo_refs(face, &mut refs),
                    Some(SplitTool::World(_)) | None => {}
                }
            }
            Self::Scale(scale) => {
                refs.steps.extend(scale.bodies.iter().map(|body| body.step));
                if let ScaleCenter::Vertex(Some(vertex)) = &scale.center {
                    topo_refs(vertex, &mut refs);
                }
            }
            Self::Gear(gear) => match &gear.center {
                GearCenter::Origin => {}
                GearCenter::Face(reference) | GearCenter::Edge(reference) => {
                    topo_refs(reference, &mut refs);
                }
                GearCenter::Point { sketch, .. } => refs.steps.push(*sketch),
            },
            Self::Draft(draft) => {
                for face in &draft.faces {
                    topo_refs(face, &mut refs);
                }
                if let Some(neutral) = &draft.neutral {
                    plane_refs(neutral, &mut refs);
                }
            }
            Self::DeleteFace(delete) => {
                for face in &delete.faces {
                    topo_refs(face, &mut refs);
                }
            }
            Self::OffsetFace(offset) => {
                for face in &offset.faces {
                    topo_refs(face, &mut refs);
                }
            }
            Self::MoveFace(m) => {
                for face in &m.faces {
                    topo_refs(face, &mut refs);
                }
                if let Some(axis) = &m.axis {
                    axis_refs(&axis.reference, &mut refs);
                }
            }
            Self::Thicken(thicken) => {
                for face in &thicken.faces {
                    topo_refs(face, &mut refs);
                }
            }
            Self::Thread(thread) => {
                for face in &thread.faces {
                    topo_refs(face, &mut refs);
                }
            }
        }
        refs
    }
}

fn datum_refs<'a>(datum: &'a DatumPlane, refs: &mut Refs<'a>) {
    if datum.kind.reads_base() {
        plane_refs(&datum.base, refs);
    }
    for point in datum.kind.points() {
        point_refs(point, refs);
    }
    for line in [datum.kind.line(), datum.kind.second_line()]
        .into_iter()
        .flatten()
    {
        axis_refs(&line.reference, refs);
    }
    if let Some(second) = datum.kind.second_plane() {
        plane_refs(second, refs);
    }
    if let DatumKind::Tangent {
        face: Some(face), ..
    } = &datum.kind
    {
        topo_refs(face, refs);
    }
}

/// The sketch of a contour flange's curve, also after the curve is cleared to pick another one.
fn flange_sketch(flange: &ContourFlange) -> Option<Uuid> {
    let sketch = flange.curve.sketch;
    (!sketch.is_nil()).then_some(sketch)
}

/// The sketch a coil sweeps the regions of, read only under [`CoilSection::Sketch`].
fn coil_sketch(coil: &Coil) -> Option<Uuid> {
    coil.profile
        .as_ref()
        .filter(|_| coil.section == CoilSection::Sketch)
        .map(|profile| profile.sketch_id)
}

fn sweep_sketches(sweep: &Sweep) -> Vec<Uuid> {
    let mut sketches = Vec::new();
    if sweep.round.is_none() {
        sketches.push(sweep.profile_sketch);
    }
    if sweep.along.is_empty() {
        sketches.push(sweep.path_sketch);
    }
    for curve in &sweep.along {
        match curve {
            PathCurve::Sketch { sketch, .. } if !sketches.contains(sketch) => {
                sketches.push(*sketch);
            }
            PathCurve::Sketch { .. } | PathCurve::Edge { .. } => {}
        }
    }
    let guide = sweep.guide.as_ref().filter(|_| sweep.round.is_none());
    sketches.extend(guide.map(|guide| guide.rail.sketch));
    sketches
}

fn loft_sketches(loft: &Loft) -> Vec<Uuid> {
    let mut sketches = loft.sections.clone();
    if !loft.centerline.curves.is_empty() {
        sketches.push(loft.centerline.sketch);
    }
    sketches
}

impl ModelingOperation {
    /// The failure naming the input that holds `reference`, which picking again repairs.
    #[must_use]
    #[allow(clippy::too_many_lines, reason = "one arm per kind of step")]
    pub fn pick_again(&self, reference: &TopoRef) -> Option<WalkError> {
        let on = |plane: &SketchPlane| {
            let mut refs = Refs::default();
            plane_refs(plane, &mut refs);
            refs.topo.contains(&reference)
        };
        Some(match self {
            Self::Fillet(fillet) => fillet
                .more_sets
                .iter()
                .position(|s| s.edges.contains(reference))
                .map_or_else(
                    || FilletError::MissingTarget.into(),
                    |further| WalkError::FilletSet {
                        set: further + 1,
                        error: FilletError::MissingTarget,
                    },
                ),
            Self::Chamfer(chamfer) => {
                let ChamferTarget::Edges(edges) = &chamfer.target;
                let side = chamfer.sides().iter().find(|s| s.face == *reference);
                side.and_then(|side| edges.iter().position(|e| *e == side.edge))
                    .map_or(ChamferError::MissingTarget, |edge| {
                        ChamferError::MissingSide {
                            edge: PickedEdge(Some(edge)),
                        }
                    })
                    .into()
            }
            Self::Flange(_) => FlangeError::MissingEdge.into(),
            Self::ConvertToSheet(convert) if convert.face.as_ref() == Some(reference) => {
                ConvertError::MissingFace.into()
            }
            Self::ConvertToSheet(_) => ConvertError::MissingEdge.into(),
            Self::Shell(_) => ShellError::MissingFace.into(),
            Self::Draft(draft) if draft.faces.contains(reference) => {
                DraftFacesError::MissingFace.into()
            }
            Self::Draft(_) => DraftFacesError::Neutral(PlaneError::MissingFace).into(),
            Self::Lid(_) => LidError::MissingRim.into(),
            Self::Extrude(extrude) if extrude.faces.contains(reference) => {
                ProfileError::MissingFace.into()
            }
            Self::Extrude(_) => ProfileError::Extent(ExtentError::MissingEndFace).into(),
            Self::Sketch(sketch) if on(&sketch.plane) => {
                SketchError::Plane(PlaneError::MissingFace).into()
            }
            Self::Datum(datum) => match &datum.kind {
                kind if kind.reads_base() && on(&datum.base) => PlaneError::MissingFace.into(),
                DatumKind::Angle { .. } => DatumError::Axis(AxisError::MissingEdge).into(),
                DatumKind::Midway { .. } | DatumKind::Axis(DatumAxis::Planes { .. }) => {
                    DatumError::SecondPlane(PlaneError::MissingFace).into()
                }
                DatumKind::Offset => PlaneError::MissingFace.into(),
                DatumKind::Points { .. }
                | DatumKind::Axis(DatumAxis::Points { .. })
                | DatumKind::Point(DatumPoint::At { .. }) => {
                    DatumError::Point(PointError::MissingVertex).into()
                }
                DatumKind::Point(DatumPoint::Lines {
                    second: Some(second),
                    ..
                }) if second.reference.topology() == Some(reference) => {
                    DatumError::SecondLine(AxisError::MissingEdge).into()
                }
                DatumKind::LineAndPoint { point, .. }
                    if point.as_ref().and_then(PointRef::topology) == Some(reference) =>
                {
                    DatumError::Point(PointError::MissingVertex).into()
                }
                DatumKind::LineAndPoint { .. }
                | DatumKind::Axis(DatumAxis::Line { .. })
                | DatumKind::Point(DatumPoint::Lines { .. } | DatumPoint::LineAndPlane { .. }) => {
                    DatumError::Line(AxisError::MissingEdge).into()
                }
                DatumKind::Tangent { .. } => DatumError::MissingCylinder.into(),
            },
            Self::ReferenceImage(_) => PlaneError::MissingFace.into(),
            Self::Hole(hole) if on(&hole.plane) => HoleError::Plane(PlaneError::MissingFace).into(),
            Self::Hole(hole) if hole.followed() == Some(reference) => {
                HoleError::MissingRound.into()
            }
            Self::Hole(hole) if hole.on_cylinder().is_some_and(|on| on.face == *reference) => {
                HoleError::MissingCylinder.into()
            }
            Self::Hole(hole) if hole.references.iter().any(|r| r.edge == *reference) => {
                HoleError::MissingEdge.into()
            }
            Self::Hole(hole) if hole.lined_up() == Some(reference) => {
                HoleError::MissingAlong.into()
            }
            Self::Hole(hole) if hole.drill.is_some() => HoleError::MissingEndFace.into(),
            Self::Revolve(_) => ProfileError::Axis(AxisError::MissingEdge).into(),
            Self::Sweep(_) => ProfileError::MissingPath.into(),
            Self::Coil(_) => CoilError::Axis(AxisError::MissingEdge).into(),
            Self::Gear(Gear {
                center: GearCenter::Edge(_),
                ..
            }) => GearError::MissingEdge.into(),
            Self::Gear(_) => GearError::MissingFace.into(),
            Self::Thread(_) => ThreadError::MissingFace.into(),
            Self::Pattern(Pattern::Mirror { .. }) => {
                PatternError::Plane(PlaneError::MissingFace).into()
            }
            Self::Pattern(Pattern::Linear {
                direction,
                second: Some(second),
                ..
            }) if direction.reference.topology() != Some(reference)
                && second.direction.reference.topology() == Some(reference) =>
            {
                PatternError::SecondAxis(AxisError::MissingEdge).into()
            }
            Self::Pattern(_) => PatternError::Axis(AxisError::MissingEdge).into(),
            Self::Split(_) => SplitError::Tool(PlaneError::MissingFace).into(),
            Self::Scale(_) => ScaleError::MissingVertex.into(),
            Self::Move(m) => {
                let from = m.align.as_ref()?.from.as_ref();
                if from.is_some_and(|from| from.references().contains(&reference)) {
                    MoveError::MissingFrom.into()
                } else {
                    MoveError::MissingTo.into()
                }
            }
            Self::DeleteFace(_) => DeleteFaceError::MissingFace.into(),
            Self::OffsetFace(_) => OffsetFaceError::MissingFace.into(),
            Self::MoveFace(m) if m.faces.contains(reference) => MoveFaceError::MissingFace.into(),
            Self::MoveFace(_) => MoveFaceError::Axis(AxisError::MissingEdge).into(),
            Self::Thicken(_) => ThickenError::MissingFace.into(),
            // Nothing there can be picked again.
            Self::Sketch(_)
            | Self::Hole(_)
            | Self::Loft(_)
            | Self::Import(_)
            | Self::Combine(_)
            | Self::Rib(_)
            | Self::ContourFlange(_) => return None,
        })
    }

    /// Puts each second reference in place of every one equal to the first, further ones for the
    /// same reference behind it in the lists holding it.
    pub(crate) fn replace_references(&mut self, replacements: &[(TopoRef, TopoRef)]) {
        for (index, (from, to)) in replacements.iter().enumerate() {
            if replacements[..index]
                .iter()
                .any(|(earlier, _)| earlier == from)
            {
                continue;
            }
            if let Self::Flange(flange) = self {
                flange.replace_edge(from, to);
                continue;
            }
            if let Self::ConvertToSheet(convert) = self {
                convert.replace_reference(from, to);
                continue;
            }
            for list in self.picks_mut() {
                let Some(at) = list.iter().position(|r| r == from) else {
                    continue;
                };
                let further: Vec<TopoRef> = replacements[index + 1..]
                    .iter()
                    .filter(|(f, t)| f == from && t != to && !list.contains(t))
                    .map(|(_, t)| t.clone())
                    .collect();
                let after = list.split_off(at + 1);
                list.extend(further);
                list.extend(after);
            }
            for reference in self.topo_references_mut() {
                if reference == from {
                    reference.clone_from(to);
                }
            }
        }
    }

    /// Whether this operation takes every piece of the edge or face at `reference` once it was cut.
    pub(crate) fn takes_every_piece(&self, reference: &TopoRef) -> bool {
        match self {
            Self::Extrude(extrude) => extrude.faces.contains(reference),
            Self::Fillet(_)
            | Self::Shell(_)
            | Self::DeleteFace(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Thread(_)
            | Self::Thicken(_)
            | Self::Flange(_) => true,
            Self::ConvertToSheet(convert) => convert.bends.contains(reference),
            Self::Chamfer(chamfer) => {
                let ChamferTarget::Edges(edges) = &chamfer.target;
                edges.contains(reference)
            }
            Self::Draft(draft) => draft.faces.contains(reference),
            Self::Sketch(_)
            | Self::Datum(_)
            | Self::Hole(_)
            | Self::Revolve(_)
            | Self::Sweep(_)
            | Self::Loft(_)
            | Self::Pattern(_)
            | Self::Move(_)
            | Self::ReferenceImage(_)
            | Self::Import(_)
            | Self::Combine(_)
            | Self::Coil(_)
            | Self::Split(_)
            | Self::Gear(_)
            | Self::Rib(_)
            | Self::Lid(_)
            | Self::ContourFlange(_)
            | Self::Scale(_) => false,
        }
    }

    /// Whether the circles this operation takes are only read for their axis or center.
    pub(crate) const fn takes_axis(&self) -> bool {
        matches!(
            self,
            Self::Revolve(_) | Self::Coil(_) | Self::Pattern(_) | Self::Datum(_)
        )
    }

    /// The lists of edges or faces this operation takes.
    fn picks_mut(&mut self) -> Vec<&mut Vec<TopoRef>> {
        match self {
            Self::Extrude(extrude) => vec![&mut extrude.faces],
            Self::Fillet(Fillet {
                target, more_sets, ..
            }) => {
                let first = match target {
                    FilletTarget::Edges(edges) => Some(edges),
                    FilletTarget::WholeBody | FilletTarget::Face(_) => None,
                };
                let further = more_sets.iter_mut().map(|set| &mut set.edges);
                first.into_iter().chain(further).collect()
            }
            Self::Chamfer(chamfer) => {
                let ChamferTarget::Edges(edges) = &mut chamfer.target;
                vec![edges]
            }
            Self::Shell(shell) => vec![&mut shell.faces],
            Self::Draft(draft) => vec![&mut draft.faces],
            Self::DeleteFace(delete) => vec![&mut delete.faces],
            Self::OffsetFace(offset) => vec![&mut offset.faces],
            Self::MoveFace(moved) => vec![&mut moved.faces],
            Self::Thread(thread) => vec![&mut thread.faces],
            Self::Thicken(thicken) => vec![&mut thicken.faces],
            // Flange and Convert to sheet put new edges in with their numbers.
            Self::Sketch(_)
            | Self::Datum(_)
            | Self::Hole(_)
            | Self::Revolve(_)
            | Self::Sweep(_)
            | Self::Loft(_)
            | Self::Pattern(_)
            | Self::Move(_)
            | Self::ReferenceImage(_)
            | Self::Import(_)
            | Self::Combine(_)
            | Self::Coil(_)
            | Self::Split(_)
            | Self::Gear(_)
            | Self::Rib(_)
            | Self::Lid(_)
            | Self::ContourFlange(_)
            | Self::Flange(_)
            | Self::ConvertToSheet(_)
            | Self::Scale(_) => Vec::new(),
        }
    }

    /// Has `place` hold the repair of each pick `before` lacks to where it lies, while every other
    /// pick keeps the rule it was saved with.
    pub fn place_new_picks(
        &mut self,
        before: Option<&Self>,
        place: impl Fn(&TopoRef) -> Option<TopoRef>,
    ) {
        let held = before.map_or_else(Vec::new, Self::topo_references);
        for reference in self.topo_references_mut() {
            if reference.selector != RefSelector::Single {
                continue;
            }
            let same = |held: &&&TopoRef| {
                held.name == reference.name
                    && held.fingerprint == reference.fingerprint
                    && held.adjacency == reference.adjacency
            };
            if let Some(held) = held.iter().find(same) {
                reference.selector.clone_from(&held.selector);
            } else if let Some(placed) = place(reference) {
                *reference = placed;
            }
        }
    }

    /// The bodies each field of this operation holds, with the failure naming that field, in the
    /// order [`Operation::changes_to`](crate::operation::Operation::changes_to) gives their changes.
    #[must_use]
    pub fn body_fields(&self) -> Vec<(&[BodyId], WalkError)> {
        match self {
            Self::Move(moved) => vec![(moved.body.as_slice(), MoveError::MissingBody.into())],
            Self::Combine(combine) => vec![
                (
                    combine.target.as_slice(),
                    CombineError::MissingTarget.into(),
                ),
                (&combine.tools, CombineError::MissingTool.into()),
            ],
            Self::Pattern(pattern) => match pattern.source() {
                PatternSource::Bodies { bodies, .. } => {
                    vec![(bodies, PatternError::MissingBody.into())]
                }
                PatternSource::Features(_) => vec![],
            },
            Self::Split(split) => vec![(&split.bodies, SplitError::MissingBody.into())],
            Self::Scale(scale) => vec![(&scale.bodies, ScaleError::MissingBody.into())],
            Self::Sketch(_)
            | Self::Extrude(_)
            | Self::Fillet(_)
            | Self::Chamfer(_)
            | Self::Datum(_)
            | Self::Hole(_)
            | Self::Shell(_)
            | Self::Revolve(_)
            | Self::Sweep(_)
            | Self::Loft(_)
            | Self::ReferenceImage(_)
            | Self::Import(_)
            | Self::Coil(_)
            | Self::Gear(_)
            | Self::Rib(_)
            | Self::Draft(_)
            | Self::DeleteFace(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Thicken(_)
            | Self::Lid(_)
            | Self::ContourFlange(_)
            | Self::Flange(_)
            | Self::ConvertToSheet(_)
            | Self::Thread(_) => vec![],
        }
    }

    /// The bodies this operation picks.
    #[must_use]
    pub fn bodies(&self) -> Vec<&BodyId> {
        let fields = self.body_fields();
        fields.into_iter().flat_map(|(bodies, _)| bodies).collect()
    }

    /// Puts the id `now` gives in place of each body this operation picks, `None` keeping it.
    pub fn replace_bodies(&mut self, now: impl Fn(&BodyId) -> Option<BodyId>) {
        match self {
            Self::Move(moved) => {
                if let Some(body) = &mut moved.body {
                    *body = now(body).unwrap_or_else(|| body.clone());
                }
            }
            Self::Combine(combine) => {
                if let Some(target) = &mut combine.target {
                    *target = now(target).unwrap_or_else(|| target.clone());
                }
                replace_ids(&mut combine.tools, now);
            }
            Self::Pattern(pattern) => {
                if let PatternSource::Bodies { bodies, .. } = pattern.source_mut() {
                    replace_ids(bodies, now);
                }
            }
            Self::Split(split) => replace_ids(&mut split.bodies, now),
            Self::Scale(scale) => replace_ids(&mut scale.bodies, now),
            Self::Sketch(_)
            | Self::Extrude(_)
            | Self::Fillet(_)
            | Self::Chamfer(_)
            | Self::Datum(_)
            | Self::Hole(_)
            | Self::Shell(_)
            | Self::Revolve(_)
            | Self::Sweep(_)
            | Self::Loft(_)
            | Self::ReferenceImage(_)
            | Self::Import(_)
            | Self::Coil(_)
            | Self::Gear(_)
            | Self::Rib(_)
            | Self::Draft(_)
            | Self::DeleteFace(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Thicken(_)
            | Self::Lid(_)
            | Self::ContourFlange(_)
            | Self::Flange(_)
            | Self::ConvertToSheet(_)
            | Self::Thread(_) => {}
        }
    }

    /// The picks of [`ModelingOperation::topo_references`] and the other references to topology, mutable.
    #[allow(clippy::too_many_lines, reason = "one arm per kind of step")]
    fn topo_references_mut(&mut self) -> Vec<&mut TopoRef> {
        let mut refs = Vec::new();
        match self {
            Self::Sketch(sketch) => {
                plane_refs_mut(&mut sketch.plane, &mut refs);
                for (_, entity) in &mut sketch.entities {
                    if let SketchEntity::Projected { reference } = entity {
                        refs.push(Arc::make_mut(reference));
                    }
                }
            }
            Self::Extrude(extrude) => {
                if let ExtrudeExtent::UpToFace(face) = &mut extrude.extent {
                    refs.push(face);
                }
                refs.extend(&mut extrude.faces);
            }
            Self::Fillet(fillet) => {
                match &mut fillet.target {
                    FilletTarget::WholeBody => {}
                    FilletTarget::Face(face) => refs.push(face),
                    FilletTarget::Edges(edges) => refs.extend(edges),
                }
                refs.extend(fillet.end.iter_mut().flat_map(|e| e.start.references_mut()));
                for set in &mut fillet.more_sets {
                    refs.extend(&mut set.edges);
                    refs.extend(set.end.iter_mut().flat_map(|e| e.start.references_mut()));
                }
            }
            Self::Chamfer(chamfer) => {
                let ChamferTarget::Edges(edges) = &mut chamfer.target;
                refs.extend(edges);
                for side in chamfer.uneven.iter_mut().flat_map(|u| &mut u.sides) {
                    refs.extend([&mut side.edge, &mut side.face]);
                }
            }
            Self::Flange(flange) => refs.extend(&mut flange.edges),
            Self::ConvertToSheet(convert) => {
                refs.extend(&mut convert.face);
                refs.extend(&mut convert.bends);
            }
            Self::Datum(datum) => {
                if datum.kind.reads_base() {
                    plane_refs_mut(&mut datum.base, &mut refs);
                }
                match &mut datum.kind {
                    DatumKind::Offset => {}
                    DatumKind::Angle { axis: line, .. }
                    | DatumKind::Axis(DatumAxis::Line { line, .. })
                    | DatumKind::Point(DatumPoint::LineAndPlane { line }) => {
                        if let Some(line) = line {
                            axis_refs_mut(&mut line.reference, &mut refs);
                        }
                    }
                    DatumKind::Point(DatumPoint::Lines { first, second }) => {
                        for line in [first, second].into_iter().flatten() {
                            axis_refs_mut(&mut line.reference, &mut refs);
                        }
                    }
                    DatumKind::Point(DatumPoint::At { point }) => {
                        refs.extend(point.as_mut().and_then(point_ref_mut));
                    }
                    DatumKind::Points { points, .. }
                    | DatumKind::Axis(DatumAxis::Points { points, .. }) => {
                        refs.extend(points.iter_mut().filter_map(point_ref_mut));
                    }
                    DatumKind::LineAndPoint { line, point, .. } => {
                        if let Some(line) = line {
                            axis_refs_mut(&mut line.reference, &mut refs);
                        }
                        refs.extend(point.as_mut().and_then(point_ref_mut));
                    }
                    DatumKind::Tangent { face, .. } => refs.extend(face.as_deref_mut()),
                    DatumKind::Midway { second }
                    | DatumKind::Axis(DatumAxis::Planes { second, .. }) => {
                        if let Some(second) = second {
                            plane_refs_mut(second, &mut refs);
                        }
                    }
                }
            }
            Self::ReferenceImage(image) => plane_refs_mut(&mut image.plane, &mut refs),
            Self::Hole(hole) => {
                let follows = hole.followed().is_some();
                let lines_up = hole.lined_up().is_some();
                if hole.points.is_none() {
                    plane_refs_mut(&mut hole.plane, &mut refs);
                }
                if follows {
                    refs.extend(hole.concentric.as_deref_mut());
                }
                refs.extend(hole.cylinder.as_deref_mut().map(|on| &mut on.face));
                refs.extend(hole.references.iter_mut().map(|r| &mut r.edge));
                if lines_up {
                    refs.extend(hole.along.as_mut().and_then(|along| along.edge.as_mut()));
                }
                if let ExtrudeExtent::UpToFace(face) = &mut hole.extent {
                    refs.push(face);
                }
            }
            Self::Shell(shell) => refs.extend(&mut shell.faces),
            Self::Lid(lid) => refs.extend(&mut lid.rim),
            Self::Thread(thread) => refs.extend(&mut thread.faces),
            Self::Revolve(revolve) => {
                if let Some(axis) = &mut revolve.axis {
                    axis_refs_mut(&mut axis.reference, &mut refs);
                }
            }
            Self::Coil(coil) => {
                if let Some(axis) = &mut coil.axis {
                    axis_refs_mut(&mut axis.reference, &mut refs);
                }
            }
            Self::Gear(gear) => {
                if let GearCenter::Face(center) | GearCenter::Edge(center) = &mut gear.center {
                    refs.push(center);
                }
            }
            Self::Draft(draft) => {
                refs.extend(&mut draft.faces);
                if let Some(neutral) = &mut draft.neutral {
                    plane_refs_mut(neutral, &mut refs);
                }
            }
            Self::Pattern(pattern) => match pattern {
                Pattern::Mirror { plane, .. } => plane_refs_mut(plane, &mut refs),
                Pattern::Linear {
                    direction, second, ..
                } => {
                    axis_refs_mut(&mut direction.reference, &mut refs);
                    if let Some(second) = second {
                        axis_refs_mut(&mut second.direction.reference, &mut refs);
                    }
                }
                Pattern::Circular { axis, .. } => axis_refs_mut(&mut axis.reference, &mut refs),
            },
            Self::Move(m) => {
                if let Some(align) = &mut m.align {
                    if let Some(from) = &mut align.from {
                        refs.extend(from.references_mut());
                    }
                    match &mut align.to {
                        Some(AlignTo::Snap(to)) => refs.extend(to.references_mut()),
                        Some(AlignTo::Plane(plane)) => plane_refs_mut(plane, &mut refs),
                        None => {}
                    }
                }
            }
            Self::DeleteFace(delete) => refs.extend(&mut delete.faces),
            Self::OffsetFace(offset) => refs.extend(&mut offset.faces),
            Self::MoveFace(m) => {
                refs.extend(&mut m.faces);
                if let Some(axis) = &mut m.axis {
                    axis_refs_mut(&mut axis.reference, &mut refs);
                }
            }
            Self::Thicken(thicken) => refs.extend(&mut thicken.faces),
            Self::Sweep(sweep) => {
                refs.extend(sweep.along.iter_mut().filter_map(|curve| match curve {
                    PathCurve::Edge { reference, .. } => Some(&mut **reference),
                    PathCurve::Sketch { .. } => None,
                }));
            }
            Self::Split(split) => {
                if let Some(SplitTool::Face(face)) = &mut split.tool {
                    refs.push(face);
                }
            }
            Self::Scale(scale) => {
                if let ScaleCenter::Vertex(Some(vertex)) = &mut scale.center {
                    refs.push(vertex);
                }
            }
            Self::Loft(_)
            | Self::Import(_)
            | Self::Combine(_)
            | Self::Rib(_)
            | Self::ContourFlange(_) => {}
        }
        refs
    }

    /// Whether this operation changes or follows the body built so far without referencing it.
    fn acts_on_body(&self) -> bool {
        match self {
            Self::Fillet(fillet) => matches!(fillet.target, FilletTarget::WholeBody),
            Self::Shell(_)
            | Self::Hole(_)
            | Self::Rib(_)
            | Self::DeleteFace(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_) => true,
            Self::Loft(loft) if loft.is_tangent() => true,
            Self::Sketch(_)
            | Self::Extrude(_)
            | Self::Chamfer(_)
            | Self::Datum(_)
            | Self::Revolve(_)
            | Self::Sweep(_)
            | Self::Loft(_)
            | Self::Pattern(_)
            | Self::Move(_)
            | Self::ReferenceImage(_)
            | Self::Import(_)
            | Self::Combine(_)
            | Self::Coil(_)
            | Self::Split(_)
            | Self::Gear(_)
            | Self::Draft(_)
            | Self::Thicken(_)
            | Self::Lid(_)
            | Self::ContourFlange(_)
            | Self::Flange(_)
            | Self::ConvertToSheet(_)
            | Self::Scale(_)
            | Self::Thread(_) => self.material_mode() == Some(ExtrudeMode::Subtract),
        }
    }

    /// Whether this operation only removes material: a hole or a Subtract.
    pub(crate) fn is_cut(&self) -> bool {
        matches!(self, Self::Hole(_)) || self.material_mode() == Some(ExtrudeMode::Subtract)
    }

    /// How the operation combines with the part, `None` for kinds that neither add nor cut a solid of
    /// their own by a mode.
    pub(crate) const fn material_mode(&self) -> Option<ExtrudeMode> {
        match self {
            Self::Extrude(extrude) => Some(extrude.mode()),
            Self::Revolve(revolve) => Some(revolve.mode),
            Self::Sweep(sweep) => Some(sweep.mode),
            Self::Loft(loft) => Some(loft.mode),
            Self::Coil(coil) => Some(coil.mode),
            Self::Gear(gear) => Some(gear.mode()),
            Self::Thicken(thicken) => Some(thicken.mode),
            Self::Lid(_) | Self::Import(_) => Some(ExtrudeMode::NewBody),
            Self::ContourFlange(flange) => Some(flange.mode),
            Self::Sketch(_)
            | Self::Fillet(_)
            | Self::Chamfer(_)
            | Self::Datum(_)
            | Self::Hole(_)
            | Self::Shell(_)
            | Self::Pattern(_)
            | Self::Move(_)
            | Self::ReferenceImage(_)
            | Self::Combine(_)
            | Self::Split(_)
            | Self::Rib(_)
            | Self::Draft(_)
            | Self::DeleteFace(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Flange(_)
            | Self::ConvertToSheet(_)
            | Self::Scale(_)
            | Self::Thread(_) => None,
        }
    }
}

const fn adds_material(step: &Step) -> bool {
    matches!(
        step.operation.material_mode(),
        Some(ExtrudeMode::Add | ExtrudeMode::NewBody)
    )
}

/// Whether a step before `step` in `steps` puts material into the own body.
pub fn body_before(steps: &[Step], step: Uuid) -> bool {
    steps.iter().take_while(|s| s.id != step).any(adds_material)
}

/// Whether the step at `index` creates a body: the first one adding material,
/// an Import, a New body step, a Split, or a pattern of bodies or of steps adding material.
fn creates_body(steps: &[Step], index: usize) -> bool {
    if let ModelingOperation::Pattern(pattern) = &steps[index].operation {
        return match pattern.source() {
            PatternSource::Features(sources) => steps
                .iter()
                .any(|step| sources.contains(&step.id) && adds_material(step)),
            PatternSource::Bodies { bodies, .. } => !bodies.is_empty(),
        };
    }
    if let ModelingOperation::Split(split) = &steps[index].operation {
        return !split.bodies.is_empty();
    }
    match steps[index].operation.material_mode() {
        Some(ExtrudeMode::NewBody) => true,
        Some(ExtrudeMode::Add) => !steps[..index].iter().any(adds_material),
        Some(ExtrudeMode::Subtract) | None => false,
    }
}

/// The places of the steps that create a body.
fn creators(steps: &[Step]) -> Vec<usize> {
    (0..steps.len())
        .filter(|i| creates_body(steps, *i))
        .collect()
}

/// The last of the `creators` before the step at `index` when that step acts on the body and
/// every one of them is `among` the steps asked about, so it has no other body to act on.
fn body_from(
    steps: &[Step],
    creators: &[usize],
    index: usize,
    among: impl Fn(usize) -> bool,
) -> Option<usize> {
    if !steps[index].operation.acts_on_body() {
        return None;
    }
    let before = &creators[..creators.partition_point(|i| *i < index)];
    let last = before.last().copied()?;
    before.iter().all(|i| among(*i)).then_some(last)
}

/// The places of the steps that opened the body at the rim of the lid at `index`: the shells, else the cuts, else the holes.
/// None where that is unsure, as on a body drawn with its opening or imported, where a cut beside the rim is only a screw hole.
/// The rim keeps the name of the face it was, so what the lid picked says nothing of them.
fn rim_openers(steps: &[Step], index: usize) -> Vec<usize> {
    let ModelingOperation::Lid(Lid { rim: Some(rim), .. }) = &steps[index].operation else {
        return Vec::new();
    };
    let edge = rim.name.kind == SubshapeKind::Edge;
    let opened = |face: &TopoRef| {
        face.name == rim.name
            || rim.name.parents.contains(&face.name)
            || edge && rim.adjacency.contains(&face.name)
    };
    let opens = |step: &Step| {
        let ModelingOperation::Shell(shell) = &step.operation else {
            return false;
        };
        let made_wall = rim.adjacency.iter().any(|wall| made_by(wall, step.id));
        made_wall || shell.faces.iter().any(opened)
    };
    let shells: Vec<usize> = (0..index).filter(|at| opens(&steps[*at])).collect();
    if shells.is_empty() {
        cut_openers(&steps[..index], rim).unwrap_or_default()
    } else {
        shells
    }
}

/// Whether the step `id` made what `name` names, or something it was made from.
fn made_by(name: &TopoName, id: Uuid) -> bool {
    name.names().any(|name| name.step == id)
}

/// The places of the cuts all around an opening in `rim`, else of the holes in it. `None` unless every other wall beside the
/// rim comes from one outline of one extrude, so the body had no opening without them.
fn cut_openers(steps: &[Step], rim: &TopoRef) -> Option<Vec<usize>> {
    let mut drawn: BTreeMap<usize, Vec<Uuid>> = BTreeMap::new();
    let mut holes = BTreeSet::new();
    let mut names: Vec<&TopoName> = rim.adjacency.iter().collect();
    while let Some(name) = names.pop() {
        let at = || steps.iter().position(|step| step.id == name.step);
        match name.tag {
            _ if *name == rim.name || rim.name.parents.contains(name) => {}
            NameTag::ExtrudeSide { boundary } => {
                drawn.entry(at()?).or_default().push(boundary.entity);
            }
            NameTag::HoleWall { .. } => {
                holes.insert(at()?);
            }
            _ if name.parents.is_empty() => return None,
            _ => names.extend(&name.parents),
        }
    }
    let outline = |at: usize, curve: Uuid| {
        let ModelingOperation::Extrude(extrude) = &steps[at].operation else {
            return None;
        };
        let sketch = steps.iter().find(|step| step.id == extrude.sketch_id)?;
        match &sketch.operation {
            ModelingOperation::Sketch(sketch) => Some(sketch.joined_curves(curve)),
            _ => None,
        }
    };
    let (cuts, bodies): (Vec<_>, Vec<_>) = drawn
        .iter()
        .partition(|(at, _)| steps[**at].operation.material_mode() == Some(ExtrudeMode::Subtract));
    let [(body, curves)] = bodies[..] else {
        return None;
    };
    let around = outline(*body, curves[0])?;
    if !curves.iter().all(|curve| around.contains(curve)) {
        return None;
    }
    let closed = |at: usize, curves: &[Uuid]| {
        let mut left: BTreeSet<Uuid> = curves.iter().copied().collect();
        while let Some(all) = left.pop_first().and_then(|curve| outline(at, curve)) {
            if all.iter().all(|curve| curves.contains(curve)) {
                return true;
            }
            left.retain(|curve| !all.contains(curve));
        }
        false
    };
    let cuts: Vec<usize> = (cuts.into_iter())
        .filter(|(at, curves)| closed(**at, curves))
        .map(|(at, _)| *at)
        .collect();
    Some(if cuts.is_empty() {
        holes.into_iter().collect()
    } else {
        cuts
    })
}

/// The last step that opened the rim of the lid at `index` when every one that did is `among` the
/// steps asked about, so nothing else opens it.
fn rim_from(steps: &[Step], index: usize, among: impl Fn(usize) -> bool) -> Option<usize> {
    let openers = rim_openers(steps, index);
    let last = openers.last().copied()?;
    openers.iter().all(|at| among(*at)).then_some(last)
}

impl PersistentData {
    /// The steps, later then earlier, whose order moving the steps at `moved` into the gap `to`
    /// would reverse although the later one uses the earlier, by reference, by acting on a
    /// body that only steps on the other side create or by closing a rim that only they opened.
    #[must_use]
    pub fn order_blocker(&self, moved: Range<usize>, to: usize) -> Option<(usize, usize)> {
        let steps = self.steps();
        let to = to.min(steps.len());
        if moved.end > steps.len() {
            return None;
        }
        let creators = creators(steps);
        let used = |later: usize, among: &Range<usize>| {
            let named = steps[later].operation.referenced_steps();
            let referenced = among
                .clone()
                .rev()
                .find(|earlier| named.contains(&steps[*earlier].id));
            referenced
                .max(body_from(steps, &creators, later, |i| among.contains(&i)))
                .max(rim_from(steps, later, |i| among.contains(&i)))
        };
        let (mut later, earlier) = if to < moved.start {
            let passed = to..moved.start;
            (moved, passed)
        } else {
            (moved.end..to, moved)
        };
        later.find_map(|later| Some((later, used(later, &earlier)?)))
    }

    /// Unsuppressed steps beside `ids` that build on one of them directly or through other steps,
    /// in timeline order. A step acting on the body builds on them once every body is theirs, a
    /// lid once they are all that opened its rim.
    #[must_use]
    pub fn dependents(&self, ids: &[Uuid]) -> Vec<Uuid> {
        let steps = self.steps();
        let creators = creators(steps);
        let mut affected = ids.to_vec();
        for (index, step) in steps.iter().enumerate() {
            if !ids.contains(&step.id)
                && !step.suppressed
                && (step
                    .operation
                    .referenced_steps()
                    .iter()
                    .any(|r| affected.contains(r))
                    || body_from(steps, &creators, index, |i| affected.contains(&steps[i].id))
                        .is_some()
                    || rim_from(steps, index, |i| affected.contains(&steps[i].id)).is_some())
            {
                affected.push(step.id);
            }
        }
        affected.split_off(ids.len())
    }
}

fn axis_refs<'a>(axis: &'a AxisRef, refs: &mut Refs<'a>) {
    match axis {
        AxisRef::World(_) => {}
        AxisRef::Datum(id) | AxisRef::DatumAxis(id) => refs.steps.push(*id),
        AxisRef::SketchLine { sketch, .. } => refs.steps.push(*sketch),
        AxisRef::Edge(reference) | AxisRef::Face(reference) => topo_refs(reference, refs),
    }
}

fn move_refs<'a>(m: &'a MoveBody, refs: &mut Refs<'a>) {
    refs.steps.extend(m.body.as_ref().map(|body| body.step));
    let Some(align) = &m.align else {
        return;
    };
    if let Some(from) = &align.from {
        refs.topo.extend(from.references());
    }
    match &align.to {
        Some(AlignTo::Snap(to)) => refs.topo.extend(to.references()),
        Some(AlignTo::Plane(plane)) => plane_refs(plane, refs),
        None => {}
    }
}

fn point_refs<'a>(point: &'a PointRef, refs: &mut Refs<'a>) {
    match point {
        PointRef::Vertex(reference) | PointRef::CircleCenter(reference) => {
            topo_refs(reference, refs);
        }
        PointRef::SketchPoint { sketch: step, .. } | PointRef::Datum(step) => {
            refs.steps.push(*step);
        }
    }
}

fn point_ref_mut(point: &mut PointRef) -> Option<&mut TopoRef> {
    match point {
        PointRef::Vertex(reference) | PointRef::CircleCenter(reference) => Some(reference),
        PointRef::SketchPoint { .. } | PointRef::Datum(_) => None,
    }
}

fn plane_refs<'a>(plane: &'a SketchPlane, refs: &mut Refs<'a>) {
    match plane {
        SketchPlane::World(_) => {}
        SketchPlane::Offset { base, .. } => plane_refs(base, refs),
        SketchPlane::Datum(id) => refs.steps.push(*id),
        SketchPlane::Face { reference, .. } => topo_refs(reference, refs),
    }
}

fn hole_refs<'a>(hole: &'a Hole, refs: &mut Refs<'a>) {
    match &hole.points {
        None => plane_refs(&hole.plane, refs),
        Some(points) => refs.steps.push(points.sketch),
    }
    if let Some(round) = hole.followed() {
        topo_refs(round, refs);
    }
    if let Some(on) = hole.on_cylinder() {
        topo_refs(&on.face, refs);
    }
    for reference in &hole.references {
        topo_refs(&reference.edge, refs);
    }
    if let Some(edge) = hole.lined_up() {
        topo_refs(edge, refs);
    }
    extent_refs(&hole.extent, refs);
}

fn extent_refs<'a>(extent: &'a ExtrudeExtent, refs: &mut Refs<'a>) {
    match extent {
        ExtrudeExtent::UpToFace(face) => topo_refs(face, refs),
        ExtrudeExtent::UpToDatum(id) => refs.steps.push(*id),
        _ => {}
    }
}

fn axis_refs_mut<'a>(axis: &'a mut AxisRef, refs: &mut Vec<&'a mut TopoRef>) {
    match axis {
        AxisRef::Edge(reference) | AxisRef::Face(reference) => refs.push(reference),
        AxisRef::World(_)
        | AxisRef::Datum(_)
        | AxisRef::DatumAxis(_)
        | AxisRef::SketchLine { .. } => {}
    }
}

fn plane_refs_mut<'a>(plane: &'a mut SketchPlane, refs: &mut Vec<&'a mut TopoRef>) {
    match plane {
        SketchPlane::Face { reference, .. } => refs.push(reference),
        SketchPlane::Offset { base, .. } => plane_refs_mut(base, refs),
        SketchPlane::World(_) | SketchPlane::Datum(_) => {}
    }
}

fn topo_refs<'a>(reference: &'a TopoRef, refs: &mut Refs<'a>) {
    refs.topo.push(reference);
}

/// What an operation references: its picks on topology and other steps.
#[derive(Default)]
struct Refs<'a> {
    steps: Vec<Uuid>,
    topo: Vec<&'a TopoRef>,
}

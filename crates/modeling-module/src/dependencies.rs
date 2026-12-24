//! Which steps build on which: the references between steps of the timeline.

use crate::operation::chamfer::ChamferTarget;
use crate::operation::coil::{Coil, CoilSection};
use crate::operation::datum::{DatumKind, DatumPlane};
use crate::operation::datum_axis::DatumAxis;
use crate::operation::datum_point::DatumPoint;
use crate::operation::extrude::{ExtrudeExtent, ExtrudeMode};
use crate::operation::fillet::FilletTarget;
use crate::operation::loft::Loft;
use crate::operation::path::{Path3d, PathBase, PathPoint};
use crate::operation::pattern::{AxisRef, Pattern, PatternSource};
use crate::operation::point::PointRef;
use crate::operation::sketch::{SketchEntity, SketchPlane};
use crate::operation::sweep::{PathCurve, Sweep};
use crate::operation::ModelingOperation;
use crate::persistent_data::{PersistentData, Step};
use crate::step_error::{
    AxisError, ChamferError, CoilError, DatumError, ExtentError, FilletError, HoleError,
    PatternError, PlaneError, PointError, ProfileError, ShellError, SketchError, WalkError,
};
use crate::topo::name::TopoRef;
use uuid::Uuid;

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

    /// Sketches whose regions or curves this operation builds geometry from, and 3D paths it runs along.
    #[must_use]
    pub fn consumed_sketches(&self) -> Vec<Uuid> {
        match self {
            Self::Extrude(extrude) if extrude.faces.is_empty() => vec![extrude.sketch_id],
            Self::Revolve(revolve) => vec![revolve.sketch_id],
            Self::Sweep(sweep) => sweep_sketches(sweep),
            Self::Loft(loft) => loft_sketches(loft),
            Self::Hole(hole) => hole.points.iter().map(|p| p.sketch).collect(),
            Self::Coil(coil) => coil_sketch(coil).into_iter().collect(),
            _ => vec![],
        }
    }

    /// Sketches and 3D paths this operation reads: the ones it builds from and the sketch of a line it turns about or moves along.
    #[must_use]
    pub fn read_sketches(&self) -> Vec<Uuid> {
        let axis = match self {
            Self::Revolve(revolve) => revolve.axis.as_ref(),
            Self::Datum(datum) => datum.kind.line(),
            Self::Pattern(
                Pattern::Linear {
                    direction: axis, ..
                }
                | Pattern::Circular { axis, .. },
            ) => Some(axis),
            _ => None,
        };
        let mut sketches = self.consumed_sketches();
        if let Some(AxisRef::SketchLine { sketch, .. }) = axis.map(|axis| &axis.reference) {
            sketches.push(*sketch);
        }
        let sketch_of = |point: &PointRef| match point {
            PointRef::SketchPoint { sketch, .. } => Some(*sketch),
            _ => None,
        };
        if let Self::Path(path) = self {
            sketches.extend(path_bases(path).filter_map(sketch_of));
        }
        if let Self::Datum(datum) = self {
            if let Some(AxisRef::SketchLine { sketch, .. }) =
                datum.kind.second_line().map(|line| &line.reference)
            {
                sketches.push(*sketch);
            }
            sketches.extend(datum.kind.points().iter().filter_map(sketch_of));
        }
        sketches
    }

    /// The references to this document's topology.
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
                refs.steps.push(extrude.sketch_id);
                extent_refs(&extrude.extent, &mut refs);
                for face in &extrude.faces {
                    topo_refs(face, &mut refs);
                }
            }
            Self::Fillet(fillet) => match &fillet.target {
                FilletTarget::WholeBody => {}
                FilletTarget::Face(face) => topo_refs(face, &mut refs),
                FilletTarget::Edges(edges) => {
                    for edge in edges {
                        topo_refs(edge, &mut refs);
                    }
                }
            },
            Self::Chamfer(chamfer) => {
                let ChamferTarget::Edges(edges) = &chamfer.target;
                for edge in edges {
                    topo_refs(edge, &mut refs);
                }
            }
            Self::Datum(datum) => datum_refs(datum, &mut refs),
            Self::ReferenceImage(image) => plane_refs(&image.plane, &mut refs),
            Self::Hole(hole) => {
                match &hole.points {
                    None => plane_refs(&hole.plane, &mut refs),
                    Some(points) => refs.steps.push(points.sketch),
                }
                for reference in &hole.references {
                    topo_refs(&reference.edge, &mut refs);
                }
                extent_refs(&hole.extent, &mut refs);
            }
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
                refs.steps.extend(sweep_sketches(sweep));
                for curve in &sweep.along {
                    if let PathCurve::Edge { reference, .. } = curve {
                        topo_refs(reference, &mut refs);
                    }
                }
            }
            Self::Loft(loft) => refs.steps.extend(loft_sketches(loft)),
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
            }
            Self::Path(path) => {
                for base in path_bases(path) {
                    point_refs(base, &mut refs);
                }
            }
            Self::Import(_) => {}
            Self::Move(m) => refs.steps.extend(m.body.as_ref().map(|body| body.step)),
            Self::Combine(c) => refs
                .steps
                .extend(c.target.iter().chain(&c.tools).map(|body| body.step)),
            Self::Coil(coil) => {
                refs.steps.extend(coil_sketch(coil));
                if let Some(axis) = &coil.axis {
                    axis_refs(&axis.reference, &mut refs);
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

/// The picked points that points of `path` are measured from.
fn path_bases(path: &Path3d) -> impl Iterator<Item = &PointRef> {
    path.points.iter().filter_map(|point| point.from.picked())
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
            PathCurve::Sketch { sketch: step, .. } | PathCurve::Path { step }
                if !sketches.contains(step) =>
            {
                sketches.push(*step);
            }
            PathCurve::Sketch { .. } | PathCurve::Path { .. } | PathCurve::Edge { .. } => {}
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
    pub fn pick_again(&self, reference: &TopoRef) -> Option<WalkError> {
        let on = |plane: &SketchPlane| {
            let mut refs = Refs::default();
            plane_refs(plane, &mut refs);
            refs.topo.contains(&reference)
        };
        Some(match self {
            Self::Fillet(_) => FilletError::MissingTarget.into(),
            Self::Chamfer(_) => ChamferError::MissingTarget.into(),
            Self::Shell(_) => ShellError::MissingFace.into(),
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
            Self::Hole(hole) if hole.references.iter().any(|r| r.edge == *reference) => {
                HoleError::MissingEdge.into()
            }
            Self::Hole(hole) if hole.drill.is_some() => HoleError::MissingEndFace.into(),
            Self::Revolve(_) => ProfileError::Axis(AxisError::MissingEdge).into(),
            Self::Sweep(_) => ProfileError::MissingPath.into(),
            Self::Coil(_) => CoilError::Axis(AxisError::MissingEdge).into(),
            Self::Pattern(Pattern::Mirror { .. }) => {
                PatternError::Plane(PlaneError::MissingFace).into()
            }
            Self::Pattern(_) => PatternError::Axis(AxisError::MissingEdge).into(),
            Self::Path(path) => {
                let held = |base: &PointRef| base.topology() == Some(reference);
                let lost = |point: &PathPoint| point.from.picked().is_some_and(held);
                let point = path.points.iter().position(lost)? + 1;
                let error = PointError::MissingVertex;
                WalkError::PathPoint { point, error }
            }
            _ => return None,
        })
    }

    /// Puts `to` in place of every reference equal to `from`.
    pub(crate) fn replace_reference(&mut self, from: &TopoRef, to: &TopoRef) {
        for reference in self.topo_references_mut() {
            if reference == from {
                reference.clone_from(to);
            }
        }
    }

    /// The same references as [`ModelingOperation::topo_references`], mutable.
    fn topo_references_mut(&mut self) -> Vec<&mut TopoRef> {
        let mut refs = Vec::new();
        match self {
            Self::Sketch(sketch) => {
                plane_refs_mut(&mut sketch.plane, &mut refs);
                for (_, entity) in &mut sketch.entities {
                    if let SketchEntity::Projected { reference } = entity {
                        refs.push(reference);
                    }
                }
            }
            Self::Extrude(extrude) => {
                if let ExtrudeExtent::UpToFace(face) = &mut extrude.extent {
                    refs.push(face);
                }
                refs.extend(&mut extrude.faces);
            }
            Self::Fillet(fillet) => match &mut fillet.target {
                FilletTarget::WholeBody => {}
                FilletTarget::Face(face) => refs.push(face),
                FilletTarget::Edges(edges) => refs.extend(edges),
            },
            Self::Chamfer(chamfer) => {
                let ChamferTarget::Edges(edges) = &mut chamfer.target;
                refs.extend(edges);
            }
            Self::Datum(datum) => datum_refs_mut(datum, &mut refs),
            Self::ReferenceImage(image) => plane_refs_mut(&mut image.plane, &mut refs),
            Self::Hole(hole) => {
                if hole.points.is_none() {
                    plane_refs_mut(&mut hole.plane, &mut refs);
                }
                refs.extend(hole.references.iter_mut().map(|r| &mut r.edge));
                if let ExtrudeExtent::UpToFace(face) = &mut hole.extent {
                    refs.push(face);
                }
            }
            Self::Shell(shell) => refs.extend(&mut shell.faces),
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
            Self::Pattern(pattern) => match pattern {
                Pattern::Mirror { plane, .. } => plane_refs_mut(plane, &mut refs),
                Pattern::Linear {
                    direction: axis, ..
                }
                | Pattern::Circular { axis, .. } => axis_refs_mut(&mut axis.reference, &mut refs),
            },
            Self::Sweep(sweep) => {
                refs.extend(sweep.along.iter_mut().filter_map(|curve| match curve {
                    PathCurve::Edge { reference, .. } => Some(&mut **reference),
                    PathCurve::Sketch { .. } | PathCurve::Path { .. } => None,
                }));
            }
            Self::Path(path) => {
                refs.extend(path.points.iter_mut().filter_map(|point| {
                    let PathBase::Point(base) = &mut point.from else {
                        return None;
                    };
                    point_ref_mut(base)
                }));
            }
            Self::Loft(_) | Self::Import(_) | Self::Move(_) | Self::Combine(_) => {}
        }
        refs
    }

    /// Whether this operation changes the body built so far without referencing it.
    fn acts_on_body(&self) -> bool {
        match self {
            Self::Fillet(fillet) => matches!(fillet.target, FilletTarget::WholeBody),
            Self::Shell(_) | Self::Hole(_) => true,
            _ => self.material_mode() == Some(ExtrudeMode::Subtract),
        }
    }

    const fn material_mode(&self) -> Option<ExtrudeMode> {
        match self {
            Self::Extrude(extrude) => Some(extrude.mode()),
            Self::Revolve(revolve) => Some(revolve.mode),
            Self::Sweep(sweep) => Some(sweep.mode),
            Self::Loft(loft) => Some(loft.mode),
            Self::Coil(coil) => Some(coil.mode),
            _ => None,
        }
    }
}

/// Whether a step before `step` in `steps` puts material into the own body.
pub fn body_before(steps: &[Step], step: Uuid) -> bool {
    steps.iter().take_while(|s| s.id != step).any(|s| {
        matches!(s.operation, ModelingOperation::Import(_))
            || matches!(
                s.operation.material_mode(),
                Some(ExtrudeMode::Add | ExtrudeMode::NewBody)
            )
    })
}

/// Whether the step at `index` creates a body: the first one adding material,
/// a New body step, or a pattern of bodies or of steps adding material.
fn creates_body(steps: &[Step], index: usize) -> bool {
    let adds = |step: &Step| {
        matches!(
            step.operation.material_mode(),
            Some(ExtrudeMode::Add | ExtrudeMode::NewBody)
        )
    };
    if let ModelingOperation::Pattern(pattern) = &steps[index].operation {
        return match pattern.source() {
            PatternSource::Features(sources) => steps
                .iter()
                .any(|step| sources.contains(&step.id) && adds(step)),
            PatternSource::Bodies { bodies, .. } => !bodies.is_empty(),
        };
    }
    match steps[index].operation.material_mode() {
        Some(ExtrudeMode::NewBody) => true,
        Some(ExtrudeMode::Add) => !steps[..index].iter().any(adds),
        _ => false,
    }
}

/// The step before `index` that created the body, `None` with no body or several.
fn sole_creator(steps: &[Step], index: usize) -> Option<usize> {
    let mut creators = (0..index).filter(|i| creates_body(steps, *i));
    let first = creators.next()?;
    creators.next().is_none().then_some(first)
}

/// Whether the step at `later` builds on the step at `earlier`, by reference
/// or by acting on the only body, which `earlier` created.
fn uses(steps: &[Step], later: usize, earlier: usize) -> bool {
    steps[later]
        .operation
        .referenced_steps()
        .contains(&steps[earlier].id)
        || (steps[later].operation.acts_on_body() && sole_creator(steps, later) == Some(earlier))
}

impl PersistentData {
    /// The steps, later then earlier, whose order moving the step at `from`
    /// into the gap `to` would reverse although the later one uses the earlier.
    #[must_use]
    pub fn order_blocker(&self, from: usize, to: usize) -> Option<(usize, usize)> {
        let steps = self.steps();
        if from >= steps.len() {
            return None;
        }
        if to < from {
            (to..from)
                .rev()
                .find(|i| uses(steps, from, *i))
                .map(|earlier| (from, earlier))
        } else {
            (from + 1..to.min(steps.len()))
                .find(|i| uses(steps, *i, from))
                .map(|later| (later, from))
        }
    }

    /// Unsuppressed steps that build on `id` directly or through other steps, in timeline order.
    #[must_use]
    pub fn dependents(&self, id: Uuid) -> Vec<Uuid> {
        let steps = self.steps();
        let mut affected = vec![id];
        for (index, step) in steps.iter().enumerate() {
            if step.id != id
                && !step.suppressed
                && (step
                    .operation
                    .referenced_steps()
                    .iter()
                    .any(|r| affected.contains(r))
                    || (step.operation.acts_on_body()
                        && sole_creator(steps, index)
                            .is_some_and(|creator| affected.contains(&steps[creator].id))))
            {
                affected.push(step.id);
            }
        }
        affected.remove(0);
        affected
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

fn datum_refs_mut<'a>(datum: &'a mut DatumPlane, refs: &mut Vec<&'a mut TopoRef>) {
    if datum.kind.reads_base() {
        plane_refs_mut(&mut datum.base, refs);
    }
    match &mut datum.kind {
        DatumKind::Offset => {}
        DatumKind::Angle { axis: line, .. }
        | DatumKind::Axis(DatumAxis::Line { line, .. })
        | DatumKind::Point(DatumPoint::LineAndPlane { line }) => {
            if let Some(line) = line {
                axis_refs_mut(&mut line.reference, refs);
            }
        }
        DatumKind::Point(DatumPoint::Lines { first, second }) => {
            for line in [first, second].into_iter().flatten() {
                axis_refs_mut(&mut line.reference, refs);
            }
        }
        DatumKind::Point(DatumPoint::At { point }) => {
            refs.extend(point.as_mut().and_then(point_ref_mut));
        }
        DatumKind::Points { points, .. } | DatumKind::Axis(DatumAxis::Points { points, .. }) => {
            refs.extend(points.iter_mut().filter_map(point_ref_mut));
        }
        DatumKind::LineAndPoint { line, point, .. } => {
            if let Some(line) = line {
                axis_refs_mut(&mut line.reference, refs);
            }
            refs.extend(point.as_mut().and_then(point_ref_mut));
        }
        DatumKind::Tangent { face, .. } => refs.extend(face.as_deref_mut()),
        DatumKind::Midway { second } | DatumKind::Axis(DatumAxis::Planes { second, .. }) => {
            if let Some(second) = second {
                plane_refs_mut(second, refs);
            }
        }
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

/// The steps an operation references besides its references to topology.
#[derive(Default)]
struct Refs<'a> {
    steps: Vec<Uuid>,
    topo: Vec<&'a TopoRef>,
}

//! Which steps build on which: the references between steps of the timeline.

use crate::operation::chamfer::ChamferTarget;
use crate::operation::coil::{Coil, CoilSection};
use crate::operation::datum::DatumKind;
use crate::operation::extrude::{ExtrudeExtent, ExtrudeMode};
use crate::operation::fillet::{Fillet, FilletTarget};
use crate::operation::loft::Loft;
use crate::operation::pattern::{AxisRef, Pattern, PatternSource};
use crate::operation::sketch::{SketchEntity, SketchPlane};
use crate::operation::sweep::Sweep;
use crate::operation::ModelingOperation;
use crate::persistent_data::{PersistentData, Step};
use crate::step_error::{
    AxisError, ChamferError, CoilError, DatumError, ExtentError, FilletError, HoleError,
    PatternError, PlaneError, ProfileError, ShellError, SketchError, WalkError,
};
use crate::topo::name::{RefSelector, TopoRef};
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
            _ => vec![],
        }
    }

    /// Sketches this operation reads: the ones it builds from and the sketch of a line it turns about or moves along.
    #[must_use]
    pub fn read_sketches(&self) -> Vec<Uuid> {
        let axis = match self {
            Self::Revolve(revolve) => revolve.axis.as_ref(),
            Self::Datum(datum) => match &datum.kind {
                DatumKind::Angle { axis, .. } => axis.as_ref(),
                _ => None,
            },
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
        sketches
    }

    /// The references to this document's topology.
    pub(crate) fn topo_references(&self) -> Vec<&TopoRef> {
        self.references().topo
    }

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
            Self::Datum(datum) => {
                plane_refs(&datum.base, &mut refs);
                match &datum.kind {
                    DatumKind::Offset => {}
                    DatumKind::Angle { axis, .. } => {
                        if let Some(axis) = axis {
                            axis_refs(&axis.reference, &mut refs);
                        }
                    }
                    DatumKind::Midway { second } => {
                        if let Some(second) = second {
                            plane_refs(second, &mut refs);
                        }
                    }
                }
            }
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
            Self::Sweep(sweep) => refs.steps.extend(sweep_sketches(sweep)),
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

/// The sketch a coil sweeps the regions of, read only under [`CoilSection::Sketch`].
fn coil_sketch(coil: &Coil) -> Option<Uuid> {
    coil.profile
        .as_ref()
        .filter(|_| coil.section == CoilSection::Sketch)
        .map(|profile| profile.sketch_id)
}

fn sweep_sketches(sweep: &Sweep) -> Vec<Uuid> {
    let mut sketches = vec![sweep.profile_sketch, sweep.path_sketch];
    sketches.extend(sweep.guide.as_ref().map(|guide| guide.rail.sketch));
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
                _ if on(&datum.base) => PlaneError::MissingFace.into(),
                DatumKind::Angle { .. } => DatumError::Axis(AxisError::MissingEdge).into(),
                DatumKind::Midway { .. } => DatumError::SecondPlane(PlaneError::MissingFace).into(),
                DatumKind::Offset => PlaneError::MissingFace.into(),
            },
            Self::ReferenceImage(_) => PlaneError::MissingFace.into(),
            Self::Hole(hole) if on(&hole.plane) => HoleError::Plane(PlaneError::MissingFace).into(),
            Self::Hole(hole) if hole.references.iter().any(|r| r.edge == *reference) => {
                HoleError::MissingEdge.into()
            }
            Self::Hole(hole) if hole.drill.is_some() => HoleError::MissingEndFace.into(),
            Self::Revolve(_) => ProfileError::Axis(AxisError::MissingEdge).into(),
            Self::Coil(_) => CoilError::Axis(AxisError::MissingEdge).into(),
            Self::Pattern(Pattern::Mirror { .. }) => {
                PatternError::Plane(PlaneError::MissingFace).into()
            }
            Self::Pattern(_) => PatternError::Axis(AxisError::MissingEdge).into(),
            _ => return None,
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
            if let Some(list) = self.picks_mut() {
                if let Some(at) = list.iter().position(|r| r == from) {
                    let further: Vec<TopoRef> = replacements[index + 1..]
                        .iter()
                        .filter(|(f, t)| f == from && t != to && !list.contains(t))
                        .map(|(_, t)| t.clone())
                        .collect();
                    let after = list.split_off(at + 1);
                    list.extend(further);
                    list.extend(after);
                }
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
            Self::Fillet(_) | Self::Chamfer(_) | Self::Shell(_) => true,
            _ => false,
        }
    }

    /// Whether the edges this operation takes are only read for their axis.
    pub(crate) const fn takes_axis(&self) -> bool {
        matches!(
            self,
            Self::Revolve(_) | Self::Coil(_) | Self::Pattern(_) | Self::Datum(_)
        )
    }

    /// The lists of edges or faces this operation takes.
    const fn picks_mut(&mut self) -> Option<&mut Vec<TopoRef>> {
        match self {
            Self::Extrude(extrude) => Some(&mut extrude.faces),
            Self::Fillet(Fillet {
                target: FilletTarget::Edges(edges),
                ..
            }) => Some(edges),
            Self::Chamfer(chamfer) => {
                let ChamferTarget::Edges(edges) = &mut chamfer.target;
                Some(edges)
            }
            Self::Shell(shell) => Some(&mut shell.faces),
            _ => None,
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
            Self::Datum(datum) => {
                plane_refs_mut(&mut datum.base, &mut refs);
                match &mut datum.kind {
                    DatumKind::Offset => {}
                    DatumKind::Angle { axis, .. } => {
                        if let Some(axis) = axis {
                            axis_refs_mut(&mut axis.reference, &mut refs);
                        }
                    }
                    DatumKind::Midway { second } => {
                        if let Some(second) = second {
                            plane_refs_mut(second, &mut refs);
                        }
                    }
                }
            }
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
            Self::Sweep(_) | Self::Loft(_) | Self::Import(_) | Self::Move(_) | Self::Combine(_) => {
            }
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
        AxisRef::Datum(id) => refs.steps.push(*id),
        AxisRef::SketchLine { sketch, .. } => refs.steps.push(*sketch),
        AxisRef::Edge(reference) | AxisRef::Face(reference) => topo_refs(reference, refs),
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
        AxisRef::World(_) | AxisRef::Datum(_) | AxisRef::SketchLine { .. } => {}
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

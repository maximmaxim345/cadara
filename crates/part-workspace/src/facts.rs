//! What the shell's lessons and goals ask about a part: its sketches, holes, solids and rounded edges.

use crate::sketch_plane::PlanePick;
use crate::{PartWorkspace, ViewCx};
use modeling_module::expression::{names, Expression};
use modeling_module::free_curve::Chain;
use modeling_module::inputs::{HeldFiles, ProjectInputs};
use modeling_module::number::Unit;
use modeling_module::operation::extrude::{ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::Pattern;
use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchConstraint, SketchEntity, SketchPlane,
};
use modeling_module::operation::sketch_pattern::PatternKind;
use modeling_module::operation::ModelingOperation;
use modeling_module::oval::OvalPart;
use modeling_module::persistent_data::{PersistentData, Step};
use modeling_module::profile::{shown_profile, Profile, ProfileRegion, RegionLookup};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;
use workspace::{Facts, NamedNumber};

/// The closed shapes of one sketch, counted for the regions the solids made from it fill.
#[derive(Debug)]
pub struct Shapes {
    sketch: Sketch,
    /// The font files of the texts of `sketch`.
    fonts: HeldFiles,
    /// What each solid made from the sketch fills of it.
    fills: Vec<RegionSelection>,
    closed: usize,
    openings: usize,
}

impl Shapes {
    fn of(id: Uuid, sketch: Sketch, fonts: HeldFiles, fills: Vec<RegionSelection>) -> Self {
        let profile = shown_profile(id, &sketch, &fonts).unwrap_or_default();
        let openings = if fills.is_empty() {
            open_holes(&profile.drawn_filled_regions(&sketch))
        } else {
            fills
                .iter()
                .map(|selection| open_holes(&filled(&sketch, &profile, selection)))
                .sum()
        };
        Self {
            closed: profile.regions.len(),
            openings,
            sketch,
            fonts,
            fills,
        }
    }
}

/// The regions of `profile`, made from `sketch`, a solid made from `selection` fills.
fn filled<'a>(
    sketch: &Sketch,
    profile: &'a Profile,
    selection: &RegionSelection,
) -> Vec<&'a ProfileRegion> {
    match selection {
        RegionSelection::All => profile.regions.iter().collect(),
        RegionSelection::Regions(refs) => {
            let mut lookup = RegionLookup::new(profile, sketch);
            refs.iter()
                .filter_map(|r| lookup.pick(r))
                .flat_map(|picked| picked.regions)
                .collect()
        }
    }
}

/// The holes of `regions` no other of them lies in.
fn open_holes(regions: &[&ProfileRegion]) -> usize {
    regions
        .iter()
        .flat_map(|region| &region.holes)
        .filter(|hole| {
            !hole.fragments.iter().any(|(rim, _)| {
                regions
                    .iter()
                    .any(|other| other.outer.fragments.iter().any(|(key, _)| key == rim))
            })
        })
        .count()
}

/// How the step changes the solids and which regions of its sketch it takes, `None` for one that makes none.
fn solid(operation: &ModelingOperation) -> Option<(ExtrudeMode, RegionSelection)> {
    match operation {
        ModelingOperation::Extrude(e) => Some((e.mode(), e.regions.clone())),
        ModelingOperation::Revolve(r) => Some((r.mode, r.regions.clone())),
        ModelingOperation::Sweep(s) => Some((s.mode, s.regions.clone())),
        ModelingOperation::Coil(c) => Some((c.mode, RegionSelection::All)),
        ModelingOperation::Loft(l) => Some((l.mode, RegionSelection::All)),
        _ => None,
    }
}

/// Whether `pattern` adds at least one copy.
const fn repeats(pattern: &Pattern) -> bool {
    match pattern {
        Pattern::Mirror { .. } => true,
        Pattern::Linear { count, .. } | Pattern::Circular { count, .. } => *count > 1,
    }
}

/// The parameter the most sizes of `counted` and the sketch being `drawn` read, the first one
/// when none is read.
fn driver(
    cx: &ViewCx<'_>,
    data: &PersistentData,
    counted: &[&Step],
    drawn: Option<&Step>,
) -> Option<NamedNumber> {
    let units = PartWorkspace::units(cx);
    let steps = || {
        counted
            .iter()
            .copied()
            .filter(|step| drawn.is_none_or(|d| d.id != step.id))
            .chain(drawn)
    };
    let mut most: Option<NamedNumber> = None;
    for parameter in data.parameters().iter() {
        let readers = data.parameters().readers(&parameter.name);
        let read: Vec<Unit> = steps()
            .flat_map(|step| {
                step.live_expressions()
                    .filter(|(_, e)| names(&e.text).iter().any(|name| readers.contains(name)))
                    .map(|(input, _)| input.unit(&step.operation))
            })
            .collect();
        if most.as_ref().is_some_and(|most| most.sizes >= read.len()) {
            continue;
        }
        let unit = read.first().copied().unwrap_or(Unit::Millimeter);
        let value = Expression::new(parameter.name.clone(), units)
            .evaluate(unit, data.parameters())
            .ok();
        #[allow(clippy::cast_possible_truncation)]
        let shown = value.map(|value| NamedNumber {
            name: parameter.name.clone(),
            number: PartWorkspace::value_text(cx, unit, value),
            thousandths: (value * 1000.0).round() as i64,
            sizes: read.len(),
        });
        most = shown.or(most);
    }
    most
}

/// The longer side of the box around the curves of `sketch`, in micrometers.
fn longer_side(sketch: &Sketch, inputs: &dyn ProjectInputs) -> Option<i64> {
    let around = |center, radius: f64| {
        sketch.point_position(center).map(|c| {
            [
                Point2D::new(c.x - radius, c.y - radius),
                Point2D::new(c.x + radius, c.y + radius),
            ]
        })
    };
    let points: Vec<Point2D> = sketch
        .entities
        .iter()
        .filter(|(id, _)| !sketch.construction.contains(id))
        .filter_map(|(id, _)| match sketch.entity(*id)? {
            SketchEntity::Line { start, end } | SketchEntity::Arc { start, end, .. } => Some(vec![
                sketch.point_position(start)?,
                sketch.point_position(end)?,
            ]),
            SketchEntity::Circle { center, radius } => around(center, radius).map(Vec::from),
            SketchEntity::Spline { through, .. } => through
                .iter()
                .map(|through| sketch.point_position(through.point))
                .collect(),
            curve @ SketchEntity::Curve(_) => {
                let [left, low, right, high] = Chain::of(sketch, &curve)?.bounds();
                Some(vec![Point2D::new(left, low), Point2D::new(right, high)])
            }
            curve @ (SketchEntity::Ellipse { .. } | SketchEntity::EllipticalArc { .. }) => {
                Some(OvalPart::of(sketch, &curve)?.points(64))
            }
            SketchEntity::Text(_) => Some(sketch.placed_text(*id, inputs)?.corners),
            SketchEntity::Projected { .. } => None,
        })
        .flatten()
        .collect();
    let extent = |along: fn(&Point2D) -> f64| {
        let (low, high) = points
            .iter()
            .map(along)
            .fold((f64::MAX, f64::MIN), |(low, high), v| {
                (low.min(v), high.max(v))
            });
        high - low
    };
    let side = extent(|p| p.x).max(extent(|p| p.y));
    #[allow(clippy::cast_possible_truncation)]
    (side.is_finite() && side > 0.0).then(|| (side * 1000.0).round() as i64)
}

/// The driving dimension that sets the longer side of `sketch`, `um` micrometers long, in millimeters.
fn sizing(sketch: &Sketch, um: i64) -> Option<f64> {
    sketch
        .constraints
        .iter()
        .filter(|(id, _)| !sketch.is_driven(*id))
        .find_map(|(_, constraint)| match *constraint {
            SketchConstraint::Distance { value, .. }
            | SketchConstraint::PointLineDistance { value, .. } => {
                #[allow(clippy::cast_precision_loss)]
                let side = um as f64 / 1000.0;
                ((value - side).abs() < 0.001).then_some(value)
            }
            _ => None,
        })
}

impl PartWorkspace {
    /// What the shell's lessons ask about the part on screen.
    pub(crate) fn lesson_facts(&self, cx: &ViewCx<'_>) -> Facts {
        let data = cx
            .view
            .open_data_by_id::<ModelingModule>(cx.data)
            .expect("the part workspace edits part data");
        let (steps, session) = (data.persistent.steps(), data.session_data);
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        let failed: Vec<Uuid> = state
            .as_ref()
            .map_or_default(|s| s.outbox.step_errors.iter().map(|e| e.step).collect());
        let draft = session.draft.as_ref().map(|draft| &draft.item);
        let drawn = draft
            .filter(|step| session.active_sketch == Some(step.id))
            .filter(|_| self.plane_pick != Some(PlanePick::First));
        let counted: Vec<&Step> = steps
            .iter()
            .filter(|step| !step.suppressed && !failed.contains(&step.id))
            .collect();
        let mut facts = Facts {
            started: !steps.is_empty() || draft.is_some(),
            sketching: drawn.is_some(),
            bodies: Self::model_in_view(cx).bodies.len(),
            dialog: draft
                .filter(|_| session.active_sketch.is_none())
                .map(|step| crate::step_kind::label(crate::step_kind::step_kind(&step.operation))),
            placing_sketch: self.plane_pick == Some(PlanePick::First),
            deselected: self.deselected_actions(cx),
            offered: self
                .suggestion_bar(cx)
                .map_or_default(|bar| bar.labels().map(str::to_owned).collect()),
            parameter: driver(cx, data.persistent, &counted, drawn),
            front: state
                .as_ref()
                .filter(|s| s.view.view_animation.is_none() && s.view.last_active_sketch.is_none())
                .map(|s| s.view.camera.front().to_array()),
            ..Facts::default()
        };
        for step in &counted {
            match solid(&step.operation) {
                Some((ExtrudeMode::Subtract, _)) => facts.openings += 1,
                Some(_) => facts.solids += 1,
                None => {}
            }
            match &step.operation {
                ModelingOperation::Hole(hole) => {
                    facts.openings += 1;
                    let drilled = hole.points.as_ref().map(|at| at.points.len());
                    facts.rows += usize::from(drilled.unwrap_or(hole.centers.len()) > 1);
                }
                ModelingOperation::Fillet(_) | ModelingOperation::Chamfer(_) => facts.rounded += 1,
                ModelingOperation::Shell(_) => facts.shells += 1,
                ModelingOperation::Pattern(pattern) => facts.rows += usize::from(repeats(pattern)),
                ModelingOperation::Revolve(_) => facts.turned += 1,
                _ => {}
            }
        }
        facts.cut = counted
            .iter()
            .find(|step| {
                matches!(step.operation, ModelingOperation::Hole(_))
                    || matches!(solid(&step.operation), Some((ExtrudeMode::Subtract, _)))
            })
            .map(|step| step.name.clone());
        let current = |step: &Step| -> Option<Sketch> {
            let ModelingOperation::Sketch(sketch) = &step.operation else {
                return None;
            };
            Some(if step.solves_in_walk() {
                Self::shown_sketch(cx, step.id, sketch)
            } else {
                sketch.clone()
            })
        };
        let source = counted
            .iter()
            .filter(|step| {
                solid(&step.operation).is_some_and(|(mode, _)| mode != ExtrudeMode::Subtract)
            })
            .find_map(|step| step.operation.consumed_sketches().into_iter().next())
            .and_then(|id| steps.iter().find(|step| step.id == id));
        facts.sketch = source
            .or_else(|| {
                let sketch = |step: &&Step| matches!(step.operation, ModelingOperation::Sketch(_));
                steps.iter().find(sketch)
            })
            .map(|step| step.name.clone());
        if let Some(sketch) = source.and_then(current) {
            facts.size_um = longer_side(&sketch, &**cx.view);
            facts.size_number = facts
                .size_um
                .and_then(|um| sizing(&sketch, um))
                .map(|value| Self::value_text(cx, Unit::Millimeter, value));
        }
        self.count_shapes(&mut facts, &**cx.view, &counted, drawn, current);
        facts
    }

    /// Adds the sketches of `counted`, with the one being drawn as `drawn` holds it, to `facts`.
    fn count_shapes(
        &self,
        facts: &mut Facts,
        inputs: &dyn ProjectInputs,
        counted: &[&Step],
        drawn: Option<&Step>,
        current: impl Fn(&Step) -> Option<Sketch>,
    ) {
        let sketches = counted
            .iter()
            .copied()
            .filter(|step| drawn.is_none_or(|d| d.id != step.id))
            .chain(drawn)
            .filter_map(|step| Some((step.id, current(step)?)));
        let mut known = self.lesson_shapes.borrow_mut();
        let mut kept = Vec::new();
        for (id, sketch) in sketches {
            let fills: Vec<RegionSelection> = counted
                .iter()
                .filter(|step| step.operation.consumed_sketches().contains(&id))
                .filter_map(|step| solid(&step.operation))
                .filter(|(mode, _)| *mode != ExtrudeMode::Subtract)
                .map(|(_, regions)| regions)
                .collect();
            let fonts = HeldFiles::of(&sketch, inputs);
            let shapes = known
                .iter()
                .position(|(of, s)| {
                    *of == id && s.sketch == sketch && s.fonts == fonts && s.fills == fills
                })
                .map_or_else(
                    || Shapes::of(id, sketch, fonts, fills),
                    |at| known.swap_remove(at).1,
                );
            facts.sketches += 1;
            facts.closed_shapes += shapes.closed;
            facts.openings += shapes.openings;
            facts.rounded += shapes.sketch.fillets.len();
            facts.rows += shapes
                .sketch
                .patterns
                .iter()
                .filter(|(_, pattern)| !matches!(pattern.kind, PatternKind::Offset { .. }))
                .count();
            for (constraint, rule) in &shapes.sketch.constraints {
                match rule {
                    SketchConstraint::EqualLength { .. } => facts.equal_lengths += 1,
                    SketchConstraint::Distance { .. }
                    | SketchConstraint::PointLineDistance { .. }
                    | SketchConstraint::Radius { .. }
                        if !shapes.sketch.is_driven(*constraint) =>
                    {
                        facts.dimensions += 1;
                    }
                    _ => {}
                }
            }
            if matches!(shapes.sketch.plane.base(), SketchPlane::Face { .. }) {
                let uses = counted
                    .iter()
                    .filter(|step| step.operation.consumed_sketches().contains(&id))
                    .filter(|step| solid(&step.operation).is_some())
                    .count();
                facts.on_faces += uses;
                let open = drawn.is_some_and(|d| d.id == id);
                facts.unused_on_face |= uses == 0 && !open && shapes.closed > 0;
            }
            facts.loose_curves |= shapes
                .sketch
                .entities
                .iter()
                .any(|(entity, _)| !shapes.sketch.construction.contains(entity));
            kept.push((id, shapes));
        }
        facts.loose_curves &= facts.closed_shapes == 0;
        *known = kept;
    }
}

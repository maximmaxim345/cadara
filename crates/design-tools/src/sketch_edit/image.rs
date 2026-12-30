//! A committed sketch for a front end that draws in its local plane.
use super::{
    axis_ends, constraint_value, problem, reserved, sketch, spline, unique, wire, BuiltModel,
    Constraint, Entity, Error, Input, ModelingOperation, PersistentData, Point2D, Sketch,
    SketchPlane, Step, ORIGIN,
};
use model_cache::ModelCache;
use modeling_module::{
    expression::{Parameter, Values, MAX_REPLACED_TEXT},
    free_curve::Chain,
    operation::{
        sketch::{projection_points, ComputeRegionsError},
        sketch_pattern::{PatternKind, PatternValue},
        sketch_polygon::SketchPolygon,
        sketch_solve::{sketch_definition, solve_sketch, SketchDefinition},
        text_path::TextPath,
    },
    oval::OvalPart,
    step_error::{SketchError, WalkError},
    topo::name::{RefSelector, TopoRef},
    ModelingModule,
};
use project::{DocumentId, ProjectView};
use sketch_solver::{ConstraintState, SolveStatus};
use std::{borrow::Cow, collections::HashSet, sync::Arc};
use texts::untranslated;
use uuid::Uuid;

const MAX_ITEMS: usize = 1024;

/// Geometry as built, including the IDs that came from projected edges and vertices.
pub struct Geometry {
    pub sketch: Sketch,
    pub projected: HashSet<Uuid>,
    /// Only present when the solver established a degree-of-freedom count.
    pub definition: Option<SketchDefinition>,
}

/// Build the named sketch in the primary data of this Part. Use only a
/// committed build, even if a session has a preview of this same step.
///
/// # Errors
/// Rejects missing, suppressed, unresolved or oversized sketches, unsupported
/// text outlines and constraints that cannot be solved.
pub fn prepare(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    id: Uuid,
) -> Result<Geometry, Error> {
    if document.is_nil() || id.is_nil() {
        return Err(Error::Invalid);
    }
    let doc = view
        .open_document(DocumentId::from_uuid(document))
        .ok_or(Error::Stale)?;
    let data = doc.primary();
    let part = doc
        .open_data_by_id::<ModelingModule>(data)
        .ok_or(Error::Invalid)?;
    let step = crate::part_edit::step(part.persistent, id)?;
    let stored = sketch(step)?;
    if step.suppressed {
        return Err(problem(untranslated("The sketch is suppressed.")));
    }
    check_edit_input(part.persistent, step, stored)?;
    if stored
        .entities
        .iter()
        .any(|(_, e)| matches!(e, Entity::Text(_)))
    {
        return Err(problem(untranslated(
            "Sketch images do not support text outlines.",
        )));
    }
    let model = crate::inspection::build(cache, view, data)?;
    if let Some(error) = model.errors.iter().find(|e| e.step == id) {
        if matches!(
            error.error,
            WalkError::Sketch(
                SketchError::TooLarge
                    | SketchError::Regions(
                        ComputeRegionsError::TooFar | ComputeRegionsError::TooManyCrossings
                    )
            )
        ) {
            return Err(Error::TooLarge);
        }
        return Err(problem(untranslated(
            "The sketch did not build. Inspect its issues before requesting an image.",
        )));
    }
    let built = unique(&model.sketches, id)?;
    // The walk can add projections and rebuild patterns.
    check_solver_input(built)?;
    // As in sketch inspection, the solver only supplies diagnostics. A plain
    // sketch builds as stored even if solving again would move its geometry.
    let held = built.with_anchors_as_fixes();
    let solved = solve_sketch(&held, None);
    match solved.status {
        SolveStatus::TooLarge => return Err(Error::TooLarge),
        SolveStatus::Inconsistent => {
            return Err(problem(untranslated(
                "The sketch constraints cannot be solved.",
            )))
        }
        SolveStatus::Converged => {}
    }
    let projected = stored
        .entities
        .iter()
        .filter(|(_, curve)| matches!(curve, Entity::Projected { .. }))
        .flat_map(|(id, _)| std::iter::once(*id).chain(projection_points(*id)))
        .collect();
    let definition = matches!(
        solved.state,
        Some(ConstraintState::FullyConstrained | ConstraintState::UnderConstrained { .. })
    )
    .then(|| sketch_definition(&held));
    Ok(Geometry {
        sketch: built.clone(),
        projected,
        definition,
    })
}

// Bound the saved step before cloning it or running a build. A small input
// can still evaluate to an oversized dimension or pattern.
pub(super) fn check_edit_input(
    part: &PersistentData,
    step: &Step,
    stored: &Sketch,
) -> Result<(), Error> {
    check(stored)?;
    if !stored.missing_a_point().is_empty() {
        return Err(problem(untranslated("A sketch curve is missing a point.")));
    }
    // The outline and ancestry in a single face or edge pick can dwarf
    // the sketch. Count each referenced name, as for a Part pattern.
    let mut left = 16 * 1024 * 1024_usize;
    let mut pick = |reference: &TopoRef| -> Result<(), Error> {
        if let RefSelector::Near(place) = &reference.selector {
            left = left
                .checked_sub(size_of_val(&place.sides[..]))
                .ok_or(Error::TooLarge)?;
        }
        for name in std::iter::once(&reference.name).chain(&reference.adjacency) {
            let size = size_of_val(name).saturating_add(name.heap_size());
            left = left.checked_sub(size).ok_or(Error::TooLarge)?;
        }
        Ok(())
    };
    if let SketchPlane::Face { reference, .. } = stored.plane.base() {
        pick(reference)?;
    }
    for (_, entity) in &stored.entities {
        if let Entity::Projected { reference } = entity {
            pick(reference)?;
        }
    }
    if !step.expressions.is_empty() {
        if step.expressions.len() > MAX_ITEMS {
            return Err(Error::TooLarge);
        }
        let mut bytes = MAX_REPLACED_TEXT;
        for (_, expression) in &step.expressions {
            bytes = bytes
                .checked_sub(expression.text.len())
                .ok_or(Error::TooLarge)?;
        }
        let resolved = part
            .resolve(step, &[])
            .map_err(|_| problem(untranslated("A sketch expression could not be evaluated.")))?;
        check(sketch(&resolved)?)?;
    }
    Ok(())
}

/// Spans whose fit points coincide, including the seam of a closed spline.
///
/// The sketch step, curve and point pair identify each contact so a repair
/// does not mask a different collapse on the same curve.
pub fn collapsed_splines(model: &BuiltModel) -> impl Iterator<Item = (Uuid, Uuid, [Uuid; 2])> + '_ {
    model.sketches.iter().flat_map(|(step, sketch)| {
        spline::collapsed(sketch).map(move |(curve, points)| (*step, curve, points))
    })
}

// Only a changed driving input needs a new solve. Compare evaluated values to
// include indirect parameter references and avoid rechecking unrelated sketches.
pub(crate) fn check_spline_parameters(
    before: &PersistentData,
    after: &PersistentData,
    host: &[Parameter],
    model: Option<&BuiltModel>,
) -> Result<(), Error> {
    use crate::part_edit::profiles::{resolved, MAX_PROFILE_WORK};

    if before.parameters() == after.parameters() {
        return Ok(());
    }
    let old_scope = before.parameters().scoped(host);
    let new_scope = after.parameters().scoped(host);
    let old_values = Values::new(&old_scope);
    let new_values = Values::new(&new_scope);
    let mut remaining = MAX_PROFILE_WORK;
    for (prior, step) in before.steps().iter().zip(after.steps()) {
        if remaining == 0 {
            break;
        }
        let ModelingOperation::Sketch(stored) = &step.operation else {
            continue;
        };
        // Parameters and overrides preserve step order. A structural change
        // or a sketch needing project inputs is checked on the actual builds.
        if step.id != prior.id
            || step.suppressed
            || prior.suppressed
            || step.expressions.is_empty()
            || !spline::has_spline(stored)
            || crate::health::sketch_cost(step, stored, None).is_none()
        {
            continue;
        }
        let changed = step.live_expressions().any(|(input, expression)| {
            if !matches!(input, Input::Dimension(_)) {
                return false;
            }
            let unit = input.unit(&step.operation);
            expression.evaluate_with(unit, &old_values)
                != expression.evaluate_with(unit, &new_values)
        });
        if !changed {
            continue;
        }
        // Only use the bounded solve when it can reproduce the walk. A
        // projection, text, formula-driven pattern or larger desktop sketch
        // still has its spans compared in collapsed_splines after rebuilding.
        let Ok(placed) = resolved(after, step, host, &mut remaining) else {
            continue;
        };
        let shown = model.map_or_else(
            || resolved(before, prior, host, &mut remaining).map(Cow::Owned),
            |model| unique(&model.sketches, step.id).map(Cow::Borrowed),
        );
        if let Ok(shown) = shown {
            spline::check_positions(&shown, &placed, &[])?;
        }
    }
    Ok(())
}

/// Validate a built sketch before computing its constraint state. A text
/// needs a usable supporting curve, even when no letters are being drawn.
pub(crate) fn check_solver_input(sketch: &Sketch) -> Result<(), Error> {
    check(sketch)?;
    check_references(sketch)
}

// The renderer limits the size and coordinates of its input. Inspection
// and edits of an existing sketch still need the ID and relation checks,
// even when its geometry is outside those limits.
pub(super) fn check_semantics(sketch: &Sketch) -> Result<(), Error> {
    check_values(sketch, |value| {
        value.is_finite().then_some(()).ok_or(Error::Invalid)
    })?;
    check_references(sketch)
}

// The solver has handles for stored points, the origin and axis ends. A
// virtual point that can be displayed need not have a solver handle.
fn solver_point(sketch: &Sketch, id: Uuid) -> bool {
    id == ORIGIN
        || axis_ends().iter().any(|(i, _)| *i == id)
        || sketch.points.iter().any(|(i, _)| *i == id)
}

// The solver can ignore dangling references during an edit. Inspection
// must not silently drop a missing projection or constraint.
fn check_references(sketch: &Sketch) -> Result<(), Error> {
    let missing = |point| !solver_point(sketch, point);
    for (entity, curve) in &sketch.entities {
        if curve.points().into_iter().any(missing)
            || curve.projected_vertex(*entity).is_some_and(missing)
        {
            return Err(problem(untranslated(
                "A sketch curve or projection is missing.",
            )));
        }
    }
    // A reference can be present without yielding a usable curve. Resolve
    // these only after proving that every fit point and arm end exists.
    for (_, entity) in &sketch.entities {
        let placed = match entity {
            Entity::Spline { .. } | Entity::Curve(_) => Chain::of(sketch, entity).is_some(),
            Entity::Ellipse { .. } | Entity::EllipticalArc { .. } => {
                OvalPart::of(sketch, entity).is_some()
            }
            Entity::Text(text) => sketch
                .entity(text.on)
                .and_then(|path| TextPath::of(&path, |id| sketch.point_position(id)))
                .is_some(),
            _ => true,
        };
        if !placed {
            return Err(problem(untranslated("A sketch curve could not be placed.")));
        }
    }
    if sketch
        .constraints
        .iter()
        .any(|(id, c)| !resolves(sketch, *id, c))
    {
        return Err(problem(untranslated(
            "A sketch constraint refers to missing or incompatible geometry.",
        )));
    }
    Ok(())
}

// A UUID can still exist after the geometry changed kind. In particular a
// radius on a line would be silently ignored by the incremental solver.
fn resolves(sketch: &Sketch, constraint: Uuid, c: &Constraint) -> bool {
    use Constraint as C;
    let point = |id| solver_point(sketch, id);
    let line = |id| matches!(sketch.entity(id), Some(Entity::Line { .. }));
    let curve = |id| {
        sketch
            .entity(id)
            .is_some_and(|e| !matches!(e, Entity::Projected { .. } | Entity::Text(_)))
    };
    let round = |id| sketch.entity(id).is_some_and(|e| e.center().is_some());
    let measured = || {
        c.measured(sketch)
            .as_ref()
            .and_then(constraint_value)
            .is_some_and(f64::is_finite)
    };
    match *c {
        C::Distance { a, b, .. } => point(a) && point(b) && measured(),
        C::PointLineDistance { point: p, .. } => point(p) && measured(),
        C::Radius { .. } | C::Angle { .. } => measured(),
        // A pattern copy can display the source arm's length but has no
        // scalar of its own for a driving dimension in the solver.
        C::ArmLength { arm, .. } => {
            measured() && (sketch.is_driven(constraint) || sketch.pattern_copy(arm).is_none())
        }
        C::Horizontal { line: id } | C::Vertical { line: id } => line(id),
        C::Parallel { a, b }
        | C::Collinear { a, b }
        | C::Perpendicular { a, b }
        | C::EqualLength { a, b } => line(a) && line(b),
        C::Coincident { .. }
        | C::HorizontalPoints { .. }
        | C::VerticalPoints { .. }
        | C::MidpointBetween { .. }
        | C::EqualDistance { .. } => c.refs().into_iter().all(point),
        C::Midpoint { point: p, line: l } => point(p) && line(l),
        C::PointOnEntity { point: p, entity } => point(p) && curve(entity),
        C::Symmetric { a, b, axis } => point(a) && point(b) && line(axis),
        C::Concentric { a, b } | C::EqualRadius { a, b } => round(a) && round(b),
        C::Tangent { a, b, .. } => curve(a) && curve(b) && !(line(a) && line(b)),
        C::Fix { geometry } => {
            let held = sketch.fixed_points(geometry);
            !held.is_empty() && held.into_iter().all(point)
        }
    }
}

// Bound the solver's input as well as the nested data copied with a sketch.
// A spline with many fit points and a pattern with many sources each count
// for more than their single entity or pattern record.
fn check(sketch: &Sketch) -> Result<(), Error> {
    let mut left = MAX_ITEMS;
    let mut charge = |n| {
        left = left.checked_sub(n).ok_or(Error::TooLarge)?;
        Ok::<_, Error>(())
    };
    for count in [
        sketch.points.len(),
        sketch.entities.len(),
        sketch.constraints.len(),
        sketch.construction.len(),
        sketch.automatic.len(),
        sketch.dimension_labels.len(),
        sketch.driven.len(),
        sketch.patterns.len(),
        sketch.polygons.len(),
        sketch.fillets.len(),
        sketch.from_circles.len(),
    ] {
        charge(count)?;
    }
    check_values(sketch, number)?;
    for (_, entity) in &sketch.entities {
        match entity {
            Entity::Spline { through, .. } => {
                charge(through.len())?;
                for length in through.iter().filter_map(|p| p.back) {
                    number(length)?;
                }
            }
            Entity::Curve(curve) => {
                charge(curve.pieces.len())?;
                for piece in &curve.pieces {
                    number(piece.span)?;
                    for point in piece.control {
                        position(point)?;
                    }
                }
            }
            Entity::Text(text) => {
                charge(
                    text.content
                        .len()
                        .saturating_add(text.font.name().len())
                        .div_ceil(128),
                )?;
                number(text.height)?;
                if text.height <= 0. {
                    return Err(Error::Invalid);
                }
            }
            _ => {}
        }
    }
    for (_, polygon) in &sketch.polygons {
        if !SketchPolygon::accepts_sides(f64::from(polygon.sides)) {
            return Err(Error::Invalid);
        }
        charge(usize::try_from(polygon.sides).map_err(|_| Error::TooLarge)?)?;
    }
    for (_, pattern) in &sketch.patterns {
        let kind = &pattern.kind;
        if !kind.fits() {
            return Err(Error::TooLarge);
        }
        let copies = kind.instances().len();
        charge(pattern.sources.len().saturating_mul(copies.max(1)))?;
        // A single copied spline can itself bring many points. Charge
        // those before the walk has a chance to expand the pattern.
        charge(pattern.source_points(sketch).len().saturating_mul(copies))?;
        if let PatternKind::Offset { right, .. } = kind {
            charge(right.len())?;
        }
        for field in PatternValue::of(kind) {
            number(field.get(kind).ok_or(Error::Invalid)?)?;
        }
    }
    for (_, fillet) in &sketch.fillets {
        charge(fillet.corners.len())?;
        for corner in &fillet.corners {
            charge(corner.constraints.len())?;
        }
    }
    Ok(())
}

fn check_values(sketch: &Sketch, validate: fn(f64) -> Result<(), Error>) -> Result<(), Error> {
    validate(sketch.plane.offset())?;
    match sketch.plane.base() {
        SketchPlane::Offset { .. } => return Err(Error::Invalid),
        SketchPlane::Face { frame_hint, .. } => {
            for value in frame_hint.origin_hint.into_iter().chain(frame_hint.x_hint) {
                validate(value)?;
            }
        }
        _ => {}
    }
    let mut ids = HashSet::new();
    for &id in sketch
        .points
        .iter()
        .map(|(id, _)| id)
        .chain(sketch.entities.iter().map(|(id, _)| id))
        .chain(sketch.constraints.iter().map(|(id, _)| id))
    {
        if id.is_nil() || reserved(id) || !ids.insert(id) {
            return Err(Error::Invalid);
        }
    }
    for (_, point) in &sketch.points {
        validate(point.pos.x)?;
        validate(point.pos.y)?;
    }
    for (_, entity) in &sketch.entities {
        if let Some(radius) = entity.saved_radius() {
            validate(radius)?;
            if radius <= 0.0 {
                return Err(Error::Invalid);
            }
        }
    }
    let mut dimensions = HashSet::new();
    for (id, constraint) in &sketch.constraints {
        if let Some(value) = constraint_value(constraint) {
            validate(value)?;
            dimensions.insert(*id);
        }
    }
    // Translation skips every driven ID, including an anchor's synthetic
    // Fix if a malformed sketch lists a point here.
    if !sketch.driven.iter().all(|id| dimensions.remove(id)) {
        return Err(problem(untranslated(
            "Each driven dimension must name a distinct sketch dimension.",
        )));
    }
    Ok(())
}

fn position(p: Point2D) -> Result<(), Error> {
    number(p.x)?;
    number(p.y)
}

const fn number(value: f64) -> Result<(), Error> {
    if !wire::coordinate(value) {
        return Err(Error::TooLarge);
    }
    Ok(())
}

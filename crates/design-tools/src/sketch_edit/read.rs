//! Bounded, explicit design records. Projected curves expose their resolved
//! geometry without exposing recovery probes or topology internals.
use super::{
    sketch, solver_report, unique, BuiltModel, Constraint, Entity, Error, Input, PersistentData,
    Plane, Sketch, SketchPlane, Step,
};
use design_commands::{text, PAGE_SIZE};
use modeling_module::operation::{
    sketch::{DistanceAxis, ResolvedFrame, ORIGIN, X_AXIS, Y_AXIS},
    sketch_commit::constraint_value,
    sketch_diagnostics::{sketch_diagnostics, SketchDiagnostics},
    sketch_polygon::{polygon_part, PolygonFit, PolygonPart},
};
use modeling_module::step_error::WalkError;
use serde_json::{json, Value};
use uuid::Uuid;

mod diagnostics;

fn curve(c: &Entity) -> Value {
    match c {
        Entity::Line { start, end } => json!({"kind":"line","start":start,"end":end}),
        Entity::Circle { center, radius } => {
            json!({"kind":"circle","center":center,"radius_mm":radius})
        }
        Entity::Arc { center, start, end } => {
            json!({"kind":"arc","center":center,"start":start,"end":end})
        }
        Entity::Ellipse {
            center,
            major,
            minor,
        } => json!({"kind":"ellipse","center":center,"major":major,"minor_mm":minor}),
        Entity::EllipticalArc {
            center,
            major,
            minor,
            start,
            end,
        } => {
            json!({"kind":"elliptical_arc","center":center,"major":major,"minor_mm":minor,"start":start,"end":end})
        }
        Entity::Projected { .. } => json!({"kind":"projected"}),
        Entity::Curve(_) => json!({"kind":"curve"}),
        Entity::Text(_) => json!({"kind":"text"}),
        Entity::Spline { through, closed } => {
            let points: Vec<_> = through.iter().take(16).map(|p| p.point).collect();
            let mut curve = json!({"kind":"spline","closed":closed,"point_count":through.len(),"through":points});
            if through.len() > points.len() {
                curve["truncated"] = json!(true);
            }
            curve
        }
    }
}

const fn relation(c: &Constraint) -> &'static str {
    match c {
        Constraint::Horizontal { .. } => "horizontal",
        Constraint::Vertical { .. } => "vertical",
        Constraint::Distance { .. } => "distance",
        Constraint::PointLineDistance { .. } => "point_line_distance",
        Constraint::Radius { .. } => "radius",
        Constraint::Angle { .. } => "angle",
        Constraint::ArmLength { .. } => "arm_length",
        Constraint::Fix { .. } => "fix",
        Constraint::Coincident { .. } => "coincident",
        Constraint::Parallel { .. } => "parallel",
        Constraint::Collinear { .. } => "collinear",
        Constraint::Perpendicular { .. } => "perpendicular",
        Constraint::EqualLength { .. } => "equal_length",
        Constraint::Tangent { .. } => "tangent",
        Constraint::PointOnEntity { .. } => "point_on_entity",
        Constraint::Symmetric { .. } => "symmetric",
        Constraint::Midpoint { .. } => "midpoint",
        Constraint::MidpointBetween { .. } => "midpoint_between",
        Constraint::EqualRadius { .. } => "equal_radius",
        Constraint::Concentric { .. } => "concentric",
        Constraint::HorizontalPoints { .. } => "horizontal_points",
        Constraint::VerticalPoints { .. } => "vertical_points",
        Constraint::EqualDistance { .. } => "equal_distance",
    }
}

fn constraint(step: &Step, shown: &Sketch, id: Uuid, c: &Constraint) -> Value {
    let mut row = json!({"kind":"constraint","id":id,"relation":relation(c),"references":c.refs(),
        "automatic":shown.is_automatic(id),"snapped":shown.snapped(id),"driven":shown.is_driven(id),"fillet":shown.fillet_owning(id)});
    if let Constraint::Distance { axis, .. } = c {
        row["axis"] = json!(match axis {
            DistanceAxis::Horizontal => "horizontal",
            DistanceAxis::Vertical => "vertical",
            DistanceAxis::Aligned => "aligned",
        });
    }
    if let Constraint::Tangent { internal, .. } = c {
        row["internal"] = json!(internal);
    }
    if let Constraint::Angle { reversed, .. } = c {
        row["reversed"] = json!(reversed);
    }
    let measured = shown.is_driven(id).then(|| c.measured(shown)).flatten();
    let value = if shown.is_driven(id) {
        measured.as_ref().and_then(constraint_value)
    } else {
        constraint_value(c)
    };
    if let Some(value) = value {
        let angle = matches!(c, Constraint::Angle { .. });
        let diameter = shown.shows_diameter(id);
        row["value"] = json!(if angle {
            value.to_degrees().abs()
        } else if diameter {
            value * 2.
        } else {
            value
        });
        row["unit"] = json!(if angle { "deg" } else { "mm" });
        row["diameter"] = json!(diameter);
        if angle {
            row["signed_deg"] = json!(value.to_degrees());
        }
        if let Some(at) = shown.dimension_label(id) {
            row["label"] = json!({"along_mm":at.along,"across_mm":at.across});
        }
        if let Some(formula) = step.formula(&Input::Dimension(id)) {
            row["expression"] = json!(text(&formula.text));
            row["length_unit"] = json!(formula.units.length.suffix());
            row["angle_unit"] = json!(formula.units.angle.suffix());
        }
    }
    row
}

/// Read one page of committed sketch items and any matching solver state.
///
/// A missing build, failed input or unusable constraint leaves the solver
/// and diagnostics null. The item IDs remain available for repairs.
///
/// # Errors
/// Reject missing, ambiguous or non-sketch step IDs.
pub fn inspect(
    part: &PersistentData,
    model: &BuiltModel,
    id: Uuid,
    offset: usize,
) -> Result<Value, Error> {
    let step = super::super::part_edit::step(part, id)?;
    let stored = sketch(step)?;
    let built = match unique(&model.sketches, id) {
        Ok(s) => Some(s),
        Err(Error::Stale) => None,
        Err(e) => return Err(e),
    };
    let shown = built.unwrap_or(stored);
    // The walk keeps drawable geometry even when an expression fails,
    // leaving a stored value in place of the requested dimension. Solving
    // that value or dropping an invalid relation would give a false rank.
    let failed_input = model
        .errors
        .iter()
        .any(|e| e.step == id && matches!(e.error, WalkError::Input(_)));
    let analysis = built
        .filter(|s| !failed_input && super::image::check_semantics(s).is_ok())
        .map(|s| sketch_diagnostics(stored, s));
    let definition = analysis.as_ref().and_then(|a| a.definition.as_ref());
    let classified = analysis.as_ref().and_then(SketchDiagnostics::classified);
    let motion = analysis.as_ref().and_then(|a| a.motion.as_ref());
    let points = shown.points.iter().map(|(i, p)| {
        let mut row = json!({
            "kind":"point","id":i,"xy_mm":[p.pos.x,p.pos.y],"fixed":p.fixed,
            "free":classified.map(|d|d.free_points.contains(i)),
            "lone":definition.map(|d|d.lone.contains(i)),
            "conflicting":definition.map(|d|d.conflicts.contains(i) || d.conflicting.contains(i)),
            "projected":stored.is_projected_point(*i),
        });
        if let Some(motion) = motion {
            diagnostics::point(&mut row, motion, *i);
        }
        row
    });
    let entities = shown.entities.iter().map(|(i,e)| {
        let polygon = shown.polygon_of(*i);
        let mut row = json!({
            "kind":"entity","id":i,"curve":curve(e),"construction":shown.construction.contains(i),
            "projected":stored.is_projected(*i),"defined":classified.map(|d|d.defined.contains(i)),
            "conflicting":definition.map(|d|d.conflicting.contains(i)),
            "pattern":shown.pattern_copy(*i).map(|p|json!({"id":p.pattern,"source":p.source,"instance":p.index})),
            "fillet":shown.fillet_owning(*i),"polygon":polygon.map(|(id,_)|id),
        });
        // Report the defining radius once, on the construction circle.
        if let Some((id,shape)) = polygon.and_then(|(id,part)| match part {
            PolygonPart::Circle => shown.polygon(id).map(|shape| (id,shape)),
            _ => None,
        }) {
            row["polygon_fit"] = json!(match shape.fit {
                PolygonFit::Inscribed => "inscribed",
                PolygonFit::Circumscribed => "circumscribed",
            });
            row["sides"] = json!(shape.sides);
            row["first_corner"] = json!(polygon_part(id, PolygonPart::Corner(0)));
        }
        row
    });
    let constraints = shown.constraints.iter().map(|(i, c)| {
        let mut row = constraint(step, shown, *i, c);
        row["conflicting"] = json!(definition.map(|d| d.conflicts.contains(i)));
        row
    });
    let dependents = part
        .dependents(&[id])
        .into_iter()
        .map(|i| json!({"kind":"dependent_step","id":i}));
    let mut items = points
        .chain(entities)
        .chain(constraints)
        .chain(dependents)
        .skip(offset)
        .take(PAGE_SIZE + 1)
        .collect::<Vec<_>>();
    let next = (items.len() > PAGE_SIZE).then(|| offset + PAGE_SIZE);
    items.truncate(PAGE_SIZE);
    let frame = model
        .sketch_frames
        .iter()
        .find(|(i, _)| *i == id)
        .map(|(_, f)| frame_report(f));
    let plane = plane_report(&shown.plane);
    Ok(
        json!({"sketch":id,"suppressed":step.suppressed,"resolved":built.is_some(),
       "plane":plane,"offset_mm":shown.plane.offset(),"frame":frame,"origin":ORIGIN,"x_axis":X_AXIS,"y_axis":Y_AXIS,
       "solver":analysis.as_ref().map(|a|solver_report(&a.solved).1),
       "diagnostics":analysis.as_ref().map(|a|diagnostics::summary(step,shown,a)),
       "items":items,"next_offset":next}),
    )
}

/// What the plane of a sketch or a reference image lies on, without its offset.
#[must_use]
pub fn plane_report(plane: &SketchPlane) -> Value {
    match plane.base() {
        SketchPlane::World(plane) => {
            json!({"kind":"world","plane":match plane {Plane::XY=>"xy",Plane::XZ=>"xz",Plane::YZ=>"yz"}})
        }
        SketchPlane::Datum(datum) => json!({"kind":"datum","id":datum}),
        SketchPlane::Face { .. } => json!({"kind":"face"}),
        SketchPlane::Offset { .. } => Value::Null,
    }
}

/// Where the plane of a sketch or a reference image lies in the document.
#[must_use]
pub fn frame_report(f: &ResolvedFrame) -> Value {
    json!({
        "origin_mm":[f.origin.x,f.origin.y,f.origin.z],"x":[f.x_axis.x,f.x_axis.y,f.x_axis.z],
        "y":[f.y_axis.x,f.y_axis.y,f.y_axis.z],"normal":[f.normal.x,f.normal.y,f.normal.z]
    })
}

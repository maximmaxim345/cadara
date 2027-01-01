//! Places a reference image the person brought in, like its dialog.
use super::{
    accepted, dialog::New, id, input, json, opened, problem, step, wire, BuiltModel, Edit, Error,
    ModelingOperation, StepTool, Tx, Value, ORDER,
};
use design_commands::{sketch_edit::coordinate, valid_distance_mm};
use modeling_module::{
    number::{Input, Number},
    operation::{reference_image::ReferenceImage, sketch::SketchPlane},
};
use texts::untranslated;
use uuid::Uuid;

fn image(operation: &ModelingOperation) -> Result<&ReferenceImage, Error> {
    match operation {
        ModelingOperation::ReferenceImage(image) => Ok(image),
        _ => Err(problem(untranslated("This step is no reference image."))),
    }
}

/// The numbers a command writes, which hold no formula afterwards.
pub fn written(edit: &Edit) -> Vec<Number> {
    let Edit::EditReferenceImage {
        x_mm,
        y_mm,
        rotation_deg,
        width_mm,
        opacity_percent,
        calibrate,
        ..
    } = edit
    else {
        return Vec::new();
    };
    let sized = calibrate.is_some();
    let numbers = [
        (Number::X, x_mm.is_some() || sized),
        (Number::Y, y_mm.is_some() || sized),
        (Number::Rotation, rotation_deg.is_some()),
        (Number::Width, width_mm.is_some() || sized),
        (Number::Opacity, opacity_percent.is_some()),
    ];
    let written = numbers.into_iter().filter(|(_, written)| *written);
    written.map(|(number, _)| number).collect()
}

/// The plane `pick` names, which has to be there already where the image stands in the Part.
/// `earlier` is the model up to the image when steps follow it.
fn plane(
    new: New,
    earlier: Option<&BuiltModel>,
    held: Uuid,
    pick: &wire::PlanePick,
) -> Result<SketchPlane, Error> {
    let plane = new.plane(pick)?.ok_or_else(|| {
        input(untranslated(
            "plane takes a flat face, and this one is not flat.",
        ))
    })?;
    let Some(earlier) = earlier else {
        return Ok(plane);
    };
    if let SketchPlane::Datum(datum) = plane {
        let order = |id| new.part.steps().iter().position(|s| s.id == id);
        return (order(datum) < order(held))
            .then_some(plane)
            .ok_or_else(|| problem(ORDER));
    }
    // A later step can make or move the face that was picked.
    let same = earlier
        .plane_frame(&plane)
        .zip(new.model.plane_frame(&plane))
        .is_some_and(|(before, now)| {
            let away = (now.origin - before.origin).dot(&before.normal);
            (now.normal - before.normal).norm() < 1e-6 && away.abs() < 1e-6
        });
    same.then_some(plane).ok_or_else(|| problem(ORDER))
}

/// Changes the image `edit` names.
pub(super) fn plan(
    new: New,
    earlier: Option<&BuiltModel>,
    edit: &Edit,
) -> Result<(Uuid, Vec<Tx>, Value), Error> {
    let Edit::EditReferenceImage {
        step: held,
        x_mm,
        y_mm,
        rotation_deg,
        width_mm,
        opacity_percent,
        flipped,
        plane: onto,
        calibrate,
        replace_expression,
    } = edit
    else {
        return Err(Error::Invalid);
    };
    let s = step(new.part, id(held)?)?;
    let stored = image(&s.operation)?;
    if s.suppressed {
        return Err(input(untranslated(
            "This step is suppressed. Turn it on with suppress before changing it.",
        )));
    }
    let numbers = written(edit);
    let formula = |number: &Number| s.formula(&Input::Number(*number)).is_some();
    if !replace_expression && numbers.iter().any(formula) {
        return Err(problem(untranslated(
            "Replace the formula explicitly or edit its parameter.",
        )));
    }
    // The points of a calibration lie where the formulas put the image.
    let resolved = new.part.resolve(s, new.outer).map_err(|_| {
        problem(untranslated(
            "A formula of this image has no value. Repair it first.",
        ))
    })?;
    let mut shown = image(&resolved.operation)?.clone();
    for (at, given) in shown.center.iter_mut().zip([x_mm, y_mm]) {
        *at = given.unwrap_or(*at);
    }
    shown.rotation_deg = rotation_deg.unwrap_or(shown.rotation_deg);
    shown.width = width_mm.unwrap_or(shown.width);
    shown.opacity = opacity_percent.unwrap_or(shown.opacity);
    shown.flipped = flipped.unwrap_or(shown.flipped);
    if let Some(pick) = onto {
        shown.plane = plane(new, earlier, s.id, pick)?;
    }
    if let Some(two) = calibrate {
        let [w, h] = shown.pixels.map(f64::from);
        let points = [two.first_px, two.second_px];
        if points.iter().any(|[x, y]| *x > w || *y > h) {
            return Err(Error::Input(format!(
                "{} {w} x {h}.",
                untranslated(
                    "The points of calibrate lie outside the image. Its size in pixels is"
                )
            )));
        }
        let [first, second] = points.map(|at| shown.at_pixel(at));
        let [across, down] = [0, 1].map(|i| two.second_px[i] - two.first_px[i]);
        if across.hypot(down) < 1.0 {
            return Err(input(untranslated(
                "The two points of calibrate have to be at least a pixel apart. Far apart they give the best size.",
            )));
        }
        let measured = (second[0] - first[0]).hypot(second[1] - first[1]);
        shown.scale_about(first, two.distance_mm / measured);
    }
    if !valid_distance_mm(shown.width) || !shown.center.into_iter().all(coordinate) {
        return Err(input(untranslated(
            "The image would be too small, too large or too far away.",
        )));
    }
    let mut made = stored.clone();
    made.plane = shown.plane.clone();
    made.flipped = shown.flipped;
    let mut operation = ModelingOperation::ReferenceImage(made);
    let target = ModelingOperation::ReferenceImage(shown.clone());
    for number in &numbers {
        let value = number.get(&target).ok_or(Error::Invalid)?;
        if number.refusal(&target, value).is_some() {
            return Err(problem(untranslated(
                "This feature has an out of range input.",
            )));
        }
        number.set(&mut operation, value);
    }
    let mut session = opened(s)?;
    let tool = StepTool::new(new.part, &session);
    let mut edits = tool.edits(&operation);
    edits.extend(tool.dropped_expressions(&numbers));
    let writes = accepted(new.part, &mut session, edits)?;
    let report = json!({"object":s.id,"x_mm":shown.center[0],"y_mm":shown.center[1],
        "rotation_deg":shown.rotation_deg,"width_mm":shown.width,"height_mm":shown.height(),
        "opacity_percent":shown.opacity,"flipped":shown.flipped});
    Ok((s.id, writes, report))
}

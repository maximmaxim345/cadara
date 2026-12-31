//! What the commands on a Drawing may write. No command writes the model a
//! view shows.
use super::{id, primary, Action, Allowed, Field, Item, Target, Value};
use crate::drawing_edit::{cut, dimensions as asked, title_field};
use design_commands::drawing_edit::{self as input, base_view_id, Edit};
use drawing_module::tool::{self, DrawingTool, Refusal};
use drawing_module::{DimensionText, Drawing, GivenTolerance, Tolerance};
use project::ProjectView;
use uuid::Uuid;

/// A new sheet with its base view.
fn sheet(view: &ProjectView, source: Uuid, seed: Uuid) -> Option<Vec<Allowed>> {
    Some(vec![
        Allowed::create(Item::Sheet, Target::Id(seed)).once(),
        Allowed::create(Item::View, Target::Id(base_view_id(seed)))
            .within(seed)
            .value(Value::Source(primary(view, source)?))
            .once(),
    ])
}

/// The fields a sheet edit gives. Another paper moves what lies on the sheet
/// so that it keeps its place in the room there is.
fn set_sheet(edit: &Edit) -> Option<Vec<Allowed>> {
    let Edit::SetSheet {
        sheet,
        paper,
        landscape,
        scale,
        projection_angle,
        length_unit,
    } = edit
    else {
        return None;
    };
    let sheet = id(sheet)?;
    let resized = paper.is_some() || landscape.is_some();
    let own = |field| Allowed::edit(Item::Sheet, field, Target::Id(sheet));
    let moved = |item| Allowed::edit(item, Field::Place, Target::Any).within(sheet);
    let shared = |field| Allowed::edit(Item::Drawing, field, Target::Id(Uuid::nil()));
    let given = [
        (paper.is_some(), own(Field::Paper)),
        (resized, own(Field::Landscape)),
        (scale.is_some(), own(Field::Scale)),
        (projection_angle.is_some(), shared(Field::ProjectionAngle)),
        (length_unit.is_some(), shared(Field::LengthUnit)),
    ];
    let mut allowed: Vec<_> = (given.into_iter())
        .filter_map(|(given, write)| given.then(|| write.once()))
        .collect();
    if resized {
        allowed.extend([moved(Item::Note), moved(Item::View), moved(Item::PartsList)]);
    }
    Some(allowed)
}

/// The view a new parts list is of. A side and a section have the list of the view they belong to.
fn add_parts_list(drawing: &Drawing, edit: &Edit, page: Uuid, seed: Uuid) -> Option<Vec<Allowed>> {
    let Edit::AddPartsList { view, balloons, .. } = edit else {
        return None;
    };
    let view = DrawingTool::new(drawing).listed_view(id(view)?).ok()?;
    let stated = Value::PartsList {
        view,
        balloons: balloons.unwrap_or(true),
    };
    let new = Allowed::create(Item::PartsList, Target::Id(seed)).within(page);
    Some(vec![new.value(stated).once()])
}

/// The fields a parts list edit gives. Parts that came since get their numbers with it.
fn edit_parts_list(edit: &Edit, page: Uuid) -> Option<Vec<Allowed>> {
    let Edit::EditPartsList {
        sheet: _,
        parts_list,
        at_mm,
        balloons,
        balloon,
    } = edit
    else {
        return None;
    };
    let list = id(parts_list)?;
    let own = |field| {
        let own = Allowed::edit(Item::PartsList, field, Target::Id(list));
        own.within(page).once()
    };
    let mut allowed = vec![own(Field::Numbers)];
    allowed.extend(at_mm.map(|_| own(Field::Place)));
    allowed.extend(balloons.map(|on| own(Field::Balloons).value(Value::Flag(on))));
    allowed.extend(balloon.map(|balloon| {
        own(Field::BalloonPlace).value(Value::Balloon {
            number: balloon.number,
            free: matches!(balloon.at_mm, input::BasePlace::Auto(_)),
        })
    }));
    Some(allowed)
}

/// Where the sheet `page` goes to stand at `position`, counted from 1.
fn order(drawing: &Drawing, page: Uuid, position: usize) -> Option<Value> {
    let place = position.checked_sub(1)?;
    let sheets = drawing.sheets();
    let mut others = (sheets.iter())
        .map(|sheet| sheet.id)
        .filter(|id| *id != page);
    (place < sheets.len()).then(|| Value::Order {
        before: others.nth(place),
        folder: None,
    })
}

/// The fields a dimension edit gives, with the tolerance and the text it
/// states. Another kind and own words can only take a tolerance away.
fn edit_dimension(drawing: &Drawing, edit: &Edit, page: Uuid) -> Option<Vec<Allowed>> {
    let Edit::EditDimension {
        sheet: _,
        dimension,
        decimals,
        kind,
        at_mm,
        tolerance,
        text,
    } = edit
    else {
        return None;
    };
    let dimension = id(dimension)?;
    let given = [
        (decimals.is_some(), Field::Decimals),
        (kind.is_some(), Field::Measures),
        (at_mm.is_some(), Field::Place),
    ];
    let given = given.into_iter().filter(|(given, _)| *given);
    let own = |field| {
        let own = Allowed::edit(Item::Dimension, field, Target::Id(dimension));
        own.within(page).once()
    };
    let mut allowed: Vec<_> = given.map(|(_, field)| own(field)).collect();
    if let Some(off) = tolerance {
        let measures = &drawing.dimension(dimension)?.measures;
        let on = kind.map_or_else(|| measures.quantity(), |kind| asked::kind(kind).quantity());
        let given = exact(off).ok()?.map(|off| GivenTolerance { on, off });
        allowed.push(own(Field::Tolerance).value(Value::Tolerance(given)));
    } else if kind.is_some() || text.is_some() {
        allowed.push(own(Field::Tolerance).value(Value::Tolerance(None)));
    }
    if let Some(text) = text {
        allowed.push(own(Field::Text).value(Value::OwnText(own_text(text).ok()?)));
    }
    Some(allowed)
}

/// The tolerance a command names, as the drawing saves it.
fn exact(off: &input::Tolerance) -> Result<Option<Tolerance>, Refusal> {
    let (_, off) = asked::deviation(off).map_err(|_| Refusal::Deviation)?;
    Ok(match off {
        Some(Tolerance::Fit(code)) => Some(Tolerance::Fit(tool::fit(&code)?)),
        off => off,
    })
}

/// The own text a command names, as the drawing saves it.
fn own_text(text: &input::DimensionText) -> Result<Option<DimensionText>, Refusal> {
    asked::own_text(text).map_or(Ok(None), tool::own_text)
}

/// A new dimension with the view, the tolerance and the text the command
/// states. What it measures and where it goes follow from its picks.
fn add_dimension(edit: &Edit, page: Uuid, new: Target) -> Option<Vec<Allowed>> {
    let Edit::AddDimension {
        view,
        tolerance,
        text,
        ..
    } = edit
    else {
        return None;
    };
    let stated = Value::Dimension {
        view: id(view)?,
        tolerance: tolerance.as_ref().map_or(Ok(None), exact).ok()?,
        text: text.as_ref().map_or(Ok(None), own_text).ok()?,
    };
    let new = Allowed::create(Item::Dimension, new).within(page);
    Some(vec![new.value(stated).once()])
}

/// The fields a view edit gives. Another model resets the exploded view, and
/// the layout keeps the views on the sheet. Each part that is to show or not
/// and does not yet is a write of its own.
fn edit_view(project: &ProjectView, drawing: &Drawing, edit: &Edit) -> Option<Vec<Allowed>> {
    let Edit::EditView {
        sheet,
        view,
        source_document,
        direction,
        explosion,
        at_mm,
        side,
        gap_mm,
        scale,
        hidden,
        tangent,
        centers,
        left_out,
        center_lines,
        line_mm,
        flip,
        whole,
    } = edit
    else {
        return None;
    };
    let (sheet, view) = (id(sheet)?, id(view)?);
    let source = source_document.is_some();
    let given = [
        (source, Field::Source),
        (direction.is_some(), Field::Direction),
        (source || explosion.is_some(), Field::Explosion),
        (at_mm.is_some(), Field::Place),
        (side.is_some(), Field::Side),
        (gap_mm.is_some(), Field::Gap),
        (scale.is_some(), Field::Scale),
        (hidden.is_some(), Field::HiddenLines),
        (tangent.is_some(), Field::TangentEdges),
        (centers.is_some(), Field::CenterMarks),
        (center_lines.is_some(), Field::CenterLines),
    ];
    let given = given.into_iter().filter(|(given, _)| *given);
    let own = |field| Allowed::edit(Item::View, field, Target::Id(view)).within(sheet);
    let mut allowed: Vec<_> = given.map(|(_, field)| own(field)).collect();
    if let Some(parts) = left_out {
        let source = match source_document {
            Some(document) => Some(primary(project, *document)?),
            None => None,
        };
        let parts = parts.iter().copied().collect();
        let differ = DrawingTool::new(drawing).leaving_out(view, source, &parts);
        allowed.extend(differ.into_iter().map(|(part, shown)| {
            let shown = Value::PartShown { part, shown };
            own(Field::HiddenParts).value(shown).once()
        }));
    }
    if let Some(line) = line_mm {
        let line = Value::CutLine(cut(*line, None, None).line);
        allowed.push(own(Field::CutLine).value(line).once());
    }
    if let Some(flip) = flip {
        allowed.push(own(Field::Flip).value(Value::Flag(*flip)).once());
    }
    if let Some(parts) = whole {
        let parts = parts.iter().copied().collect();
        let differ = DrawingTool::new(drawing).keeping_whole(view, &parts);
        allowed.extend(differ.into_iter().map(|(part, whole)| {
            let whole = Value::PartWhole { part, whole };
            own(Field::Whole).value(whole).once()
        }));
    }
    Some(allowed)
}

/// The section a new one is: of the view, along the line and with the parts whole it asks for, and
/// with the next free letter.
fn add_section(drawing: &Drawing, edit: &Edit, page: Uuid, new: Target) -> Option<Vec<Allowed>> {
    let Edit::AddSection {
        parent,
        line_mm,
        flip,
        whole,
        ..
    } = edit
    else {
        return None;
    };
    let cut = Value::Section {
        of: id(parent)?,
        cut: cut(*line_mm, *flip, whole.as_ref()),
        letter: drawing.next_letter(),
    };
    let new = Allowed::create(Item::View, new).within(page);
    Some(vec![new.value(cut).once()])
}

fn edit_note(edit: &Edit, page: Uuid) -> Option<Vec<Allowed>> {
    let Edit::EditNote {
        note, text, at_mm, ..
    } = edit
    else {
        return None;
    };
    let note = id(note)?;
    let on_page = |field| Allowed::edit(Item::Note, field, Target::Id(note)).within(page);
    let text = text.as_ref().map(|text| {
        let written = text.trim_end_matches('\n').to_owned();
        on_page(Field::Text).value(Value::Text(written)).once()
    });
    let place = at_mm.map(|_| on_page(Field::Place).once());
    Some(text.into_iter().chain(place).collect())
}

pub(super) fn effects(
    view: &ProjectView,
    drawing: &Drawing,
    edit: &Edit,
    seed: Uuid,
) -> Option<Vec<Allowed>> {
    // Every command names a sheet that is there, except those adding one.
    let page = match edit.sheet() {
        Some(sheet) => drawing.sheet(id(sheet)?)?.id,
        None => seed,
    };
    let new = Target::Id(seed);
    let text = |text: &String| Value::Text(text.trim_end_matches('\n').to_owned());
    let on_page = |item, field, target| {
        Some(Allowed::edit(item, field, Target::Id(id(target)?)).within(page))
    };
    // One of something else goes when the dimension is measured anew.
    let no_tolerance = |target| {
        let gone = on_page(Item::Dimension, Field::Tolerance, target)?;
        Some(gone.value(Value::Tolerance(None)).once())
    };
    let delete = |item, target| {
        let gone = Allowed::remove(item, Target::Id(id(target)?)).within(page);
        Some(vec![gone.once()])
    };
    match edit {
        Edit::SetSheet { .. } => set_sheet(edit),
        Edit::SetTitle { field, text, .. } => Some(vec![Allowed::edit(
            Item::Sheet,
            Field::Title(title_field(*field)),
            Target::Id(page),
        )
        .value(Value::Text(text.clone()))
        .once()]),
        Edit::RenameSheet { name, .. } => Some(vec![Allowed::edit(
            Item::Sheet,
            Field::Name,
            Target::Id(page),
        )
        .value(Value::Text(name.trim().to_owned()))
        .once()]),
        Edit::MoveSheet { position, .. } => Some(vec![Allowed::new(
            Action::Reorder,
            Item::Sheet,
            Target::Id(page),
        )
        .value(order(drawing, page, *position)?)
        .once()]),
        Edit::AddNote { text: written, .. } => Some(vec![Allowed::create(Item::Note, new)
            .within(page)
            .value(text(written))
            .once()]),
        Edit::EditNote { .. } => edit_note(edit, page),
        Edit::DeleteNote { note, .. } => delete(Item::Note, note),
        Edit::AddPartsList { .. } => add_parts_list(drawing, edit, page, seed),
        Edit::EditPartsList { .. } => edit_parts_list(edit, page),
        Edit::DeletePartsList { parts_list, .. } => delete(Item::PartsList, parts_list),
        Edit::AddDimension { .. } => add_dimension(edit, page, new),
        Edit::RepickDimension { dimension, .. } => Some(vec![
            on_page(Item::Dimension, Field::Measures, dimension)?.once(),
            // The number stays beside what it measures now.
            on_page(Item::Dimension, Field::Place, dimension)?.once(),
            no_tolerance(dimension)?,
        ]),
        Edit::EditDimension { .. } => edit_dimension(drawing, edit, page),
        Edit::ConfirmDimension { dimension, .. } => Some(vec![
            on_page(Item::Dimension, Field::Measures, dimension)?.once(),
            no_tolerance(dimension)?,
        ]),
        Edit::DeleteDimension { dimension, .. } => delete(Item::Dimension, dimension),
        Edit::StartSheet {
            source_document, ..
        }
        | Edit::AddSheet {
            source_document, ..
        } => sheet(view, *source_document, seed),
        Edit::AddBase {
            source_document, ..
        } => Some(vec![Allowed::create(Item::View, new)
            .within(page)
            .value(Value::Source(primary(view, *source_document)?))
            .once()]),
        Edit::AddSide { parent, .. } => Some(vec![Allowed::create(Item::View, new)
            .within(page)
            .value(Value::Beside(id(parent)?))
            .once()]),
        Edit::AddSection { .. } => add_section(drawing, edit, page, new),
        Edit::SetExplosion {
            view: on,
            explosion,
            ..
        } => Some(vec![on_page(Item::View, Field::Explosion, on)?
            .value(Value::Explosion(explosion.id()))
            .once()]),
        Edit::EditView { .. } => edit_view(view, drawing, edit),
        Edit::DeleteView { view: on, .. } => delete(Item::View, on),
    }
}

//! What the commands on a Drawing may write. No command writes the model a
//! view shows.
use super::{id, primary, Action, Allowed, Field, Item, Target, Value};
use crate::drawing_edit::title_field;
use design_commands::drawing_edit::{base_view_id, Edit};
use drawing_module::Drawing;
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
        allowed.extend([moved(Item::Note), moved(Item::View)]);
    }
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

/// The fields a view edit gives. Another model resets the exploded view, and
/// the layout keeps the views on the sheet.
fn edit_view(edit: &Edit) -> Option<Vec<Allowed>> {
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
    ];
    let given = given.into_iter().filter(|(given, _)| *given);
    let own = |field| Allowed::edit(Item::View, field, Target::Id(view)).within(sheet);
    Some(given.map(|(_, field)| own(field)).collect())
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
        Edit::EditNote {
            note,
            text: written,
            at_mm,
            ..
        } => {
            let mut allowed = Vec::new();
            if let Some(written) = written {
                let write = on_page(Item::Note, Field::Text, note)?;
                allowed.push(write.value(text(written)).once());
            }
            if at_mm.is_some() {
                allowed.push(on_page(Item::Note, Field::Place, note)?.once());
            }
            Some(allowed)
        }
        Edit::DeleteNote { note, .. } => delete(Item::Note, note),
        Edit::AddDimension { view: on, .. } => Some(vec![Allowed::create(Item::Dimension, new)
            .within(page)
            .value(Value::Beside(id(on)?))
            .once()]),
        Edit::RepickDimension { dimension, .. } => Some(vec![
            on_page(Item::Dimension, Field::Measures, dimension)?.once(),
            // The number stays beside what it measures now.
            on_page(Item::Dimension, Field::Place, dimension)?.once(),
        ]),
        Edit::EditDimension {
            dimension,
            decimals,
            at_mm,
            kind,
            ..
        } => {
            let given = [
                (decimals.is_some(), Field::Decimals),
                (kind.is_some(), Field::Measures),
                (at_mm.is_some(), Field::Place),
            ];
            let given = given.into_iter().filter(|(given, _)| *given);
            given
                .map(|(_, field)| Some(on_page(Item::Dimension, field, dimension)?.once()))
                .collect()
        }
        Edit::ConfirmDimension { dimension, .. } => {
            Some(vec![
                on_page(Item::Dimension, Field::Measures, dimension)?.once()
            ])
        }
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
        Edit::SetExplosion {
            view: on,
            explosion,
            ..
        } => Some(vec![on_page(Item::View, Field::Explosion, on)?
            .value(Value::Explosion(explosion.id()))
            .once()]),
        Edit::EditView { .. } => edit_view(edit),
        Edit::DeleteView { view: on, .. } => delete(Item::View, on),
    }
}

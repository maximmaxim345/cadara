//! Restore individual drawing objects. Replacing a whole sheet would copy
//! later notes into the compensation, defeating the designer's own Undo.
use super::{Change, DataId, Drawing, DrawingModule, D};
use drawing_module::{
    Dimension, DimensionChange, NoteChange, PartsTable, PartsTableChange, SheetChange, Shows,
    ViewChange,
};
use module::DataSection;
use std::iter::once;

/// Adds `more` to `writes`, and applies them to `trial`.
fn also(trial: &mut Drawing, writes: &mut Vec<D>, more: impl IntoIterator<Item = D>) {
    for write in more {
        trial.apply(write.clone());
        writes.push(write);
    }
}

/// Gives `list` its numbers and their places again.
fn given(list: &PartsTable) -> impl Iterator<Item = D> + '_ {
    let numbers = PartsTableChange::GiveNumbers(list.numbers.clone());
    let placed = list.placed.iter();
    let placed = placed.map(|(number, at)| PartsTableChange::PlaceBalloon {
        number: *number,
        at: Some(*at),
    });
    let changes = once(numbers).chain(placed);
    changes.map(|change| D::EditPartsTable {
        id: list.id,
        change,
    })
}

/// What sets the field `change` sets back to that of `d`.
fn dimension_field(d: &Dimension, change: &DimensionChange) -> DimensionChange {
    match change {
        DimensionChange::SetMeasures(_) => {
            DimensionChange::SetMeasures(Box::new(d.measures.clone()))
        }
        DimensionChange::SetPlace(_) => DimensionChange::SetPlace(d.at),
        DimensionChange::SetDecimals(_) => DimensionChange::SetDecimals(d.decimals),
        DimensionChange::SetTolerance(_) => DimensionChange::SetTolerance(d.tolerance.clone()),
        DimensionChange::SetText(_) => DimensionChange::SetText(d.text.clone()),
    }
}

pub(super) fn inverse(
    id: DataId,
    edits: &[Change],
    old: &Drawing,
    current: &Drawing,
) -> Option<Vec<D>> {
    let mut trial = current.clone();
    let mut writes = Vec::new();
    for (target, edit) in edits
        .iter()
        .rev()
        .filter_map(Change::transaction::<DrawingModule>)
    {
        if target != id || super::later::drawing(old, current, edit) {
            continue;
        }
        let write = match *edit {
            D::SetAngle(_) => D::SetAngle(old.angle()),
            D::SetLength(_) => D::SetLength(old.length()),
            D::AddSheet(ref sheet) => D::RemoveSheet(sheet.id),
            D::AddView { ref view, .. } => D::RemoveView(view.id),
            D::AddNote { ref note, .. } => D::RemoveNote(note.id),
            D::AddPartsTable(ref list) => D::RemovePartsTable(list.id),
            D::AddDimension(ref d) => D::RemoveDimension(d.id),
            D::EditSheet { id, ref change } => {
                let Some(sheet) = old.sheet(id) else { continue };
                let change = sheet_field(sheet, change);
                D::EditSheet { id, change }
            }
            D::EditView { id, ref change } => {
                let Some((_, view)) = old.view(id) else {
                    continue;
                };
                let numbered = matches!(change, ViewChange::SetSource(_));
                let change = view_field(view, change, &mut trial, &mut writes)?;
                // The list of the view forgot the parts of the model it shows again.
                if let Some(list) = old.parts_table_of(id).filter(|_| numbered) {
                    also(&mut trial, &mut writes, given(list));
                }
                D::EditView { id, change }
            }
            D::EditNote { id, ref change } => {
                let Some(note) = old.note(id) else { continue };
                let change = match change {
                    NoteChange::SetText(_) => NoteChange::SetText(note.text.clone()),
                    NoteChange::SetPlace(_) => NoteChange::SetPlace(note.at),
                };
                D::EditNote { id, change }
            }
            D::EditPartsTable { id, ref change } => {
                let Some(list) = old.parts_table(id) else {
                    continue;
                };
                let change = match change {
                    PartsTableChange::SetPlace(_) => PartsTableChange::SetPlace(list.at),
                    PartsTableChange::SetBalloons(_) => {
                        PartsTableChange::SetBalloons(list.balloons)
                    }
                    PartsTableChange::PlaceBalloon { number, .. } => {
                        PartsTableChange::PlaceBalloon {
                            number: *number,
                            at: list.placed.get(number).copied(),
                        }
                    }
                    // A number stays given, so the list comes back without it.
                    PartsTableChange::GiveNumbers(_) => {
                        let numbers = list.numbers.clone();
                        let mut list = trial.parts_table(id)?.clone();
                        list.numbers = numbers;
                        let anew = [D::RemovePartsTable(id), D::AddPartsTable(Box::new(list))];
                        also(&mut trial, &mut writes, anew);
                        continue;
                    }
                };
                D::EditPartsTable { id, change }
            }
            D::EditDimension { id, ref change } => {
                let Some(d) = old.dimension(id) else { continue };
                let change = dimension_field(d, change);
                D::EditDimension { id, change }
            }
            D::RemoveDimension(id) => D::AddDimension(Box::new(old.dimension(id)?.clone())),
            D::RemovePartsTable(id) => D::AddPartsTable(Box::new(old.parts_table(id)?.clone())),
            D::RemoveNote(id) => {
                let note = old.note(id)?.clone();
                let sheet = old.sheets().iter().find(|s| s.notes().contains(&note))?.id;
                D::AddNote { sheet, note }
            }
            D::RemoveView(id) => {
                let (sheet, view) = old.view(id)?;
                D::AddView {
                    sheet: sheet.id,
                    view: view.clone(),
                }
            }
            D::RemoveSheet(id) => D::AddSheet(old.sheet(id)?.clone()),
            D::MoveSheet { id, .. } => D::MoveSheet {
                id,
                before: follower(old, id),
            },
        };
        trial.apply(write.clone());
        writes.push(write);
    }
    (trial == *old).then_some(writes)
}

/// The sheet right after the sheet `id`, which keeps its place in the order.
pub(super) fn follower(drawing: &Drawing, id: uuid::Uuid) -> Option<uuid::Uuid> {
    let mut sheets = drawing.sheets().iter().map(|sheet| sheet.id);
    sheets.find(|sheet| *sheet == id)?;
    sheets.next()
}

pub(super) fn sheet_field(sheet: &drawing_module::Sheet, change: &SheetChange) -> SheetChange {
    match change {
        SheetChange::Rename(_) => SheetChange::Rename(sheet.name.clone()),
        SheetChange::SetPaper(_) => SheetChange::SetPaper(sheet.paper),
        SheetChange::SetLandscape(_) => SheetChange::SetLandscape(sheet.landscape),
        SheetChange::SetScale(_) => SheetChange::SetScale(sheet.scale),
        SheetChange::SetTitle { field, .. } => SheetChange::SetTitle {
            field: *field,
            text: sheet.title[*field].clone(),
        },
    }
}

fn view_field(
    view: &drawing_module::View,
    change: &ViewChange,
    trial: &mut Drawing,
    writes: &mut Vec<D>,
) -> Option<ViewChange> {
    let id = view.id;
    Some(match (change, &view.shows) {
        (ViewChange::SetScale(_), _) => ViewChange::SetScale(view.scale),
        (ViewChange::SetHidden(_), _) => ViewChange::SetHidden(view.hidden),
        (ViewChange::SetSmooth(_), _) => ViewChange::SetSmooth(view.smooth),
        (ViewChange::SetCenters(_), _) => ViewChange::SetCenters(view.centers),
        (ViewChange::SetAxes(_), _) => ViewChange::SetAxes(view.axes),
        (ViewChange::SetSide(_), Shows::Side { side, .. }) => ViewChange::SetSide(*side),
        (ViewChange::SetGap(_), Shows::Side { gap, .. }) => ViewChange::SetGap(*gap),
        (ViewChange::SetPlace(_), Shows::Model { at, .. } | Shows::Section { at, .. }) => {
            ViewChange::SetPlace(*at)
        }
        (ViewChange::SetCutLine(_), Shows::Section { cut, .. }) => ViewChange::SetCutLine(cut.line),
        (ViewChange::SetFlipped(_), Shows::Section { cut, .. }) => {
            ViewChange::SetFlipped(cut.flipped)
        }
        (&ViewChange::SetPartWhole { part, .. }, Shows::Section { cut, .. }) => {
            let whole = cut.whole.contains(&part);
            ViewChange::SetPartWhole { part, whole }
        }
        (ViewChange::SetDirection(_), Shows::Model { direction, .. }) => {
            ViewChange::SetDirection(*direction)
        }
        (ViewChange::SetExplosion(_), Shows::Model { explosion, .. }) => {
            ViewChange::SetExplosion(*explosion)
        }
        (&ViewChange::SetPartShown { part, .. }, Shows::Model { left_out, .. }) => {
            let shown = !left_out.contains(&part);
            ViewChange::SetPartShown { part, shown }
        }
        (
            ViewChange::SetSource(_),
            Shows::Model {
                source,
                explosion,
                left_out,
                ..
            },
        ) => {
            // Changing the source also clears its exploded view and what is left out.
            let hidden = left_out.iter().map(|part| ViewChange::SetPartShown {
                part: *part,
                shown: false,
            });
            for change in once(ViewChange::SetSource(*source)).chain(hidden) {
                let write = D::EditView { id, change };
                trial.apply(write.clone());
                writes.push(write);
            }
            ViewChange::SetExplosion(*explosion)
        }
        _ => return None,
    })
}

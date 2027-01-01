//! The fields the changes of a drawing set, which the review of competing writes reads
//! (`docs/specs/history-semantics.md` section 6).
//!
//! A field is named by the object that holds it and a word, such as `{ "view": "..", "field":
//! "scale" }`. Saved choices hold these names, so they stay as they are. The value of a field is
//! the change that sets it.

use crate::{
    Dimension, DimensionChange, Drawing, DrawingModule, DrawingTransaction, Note, NoteChange,
    PartsTable, PartsTableChange, Sheet, SheetChange, Shows, View, ViewChange,
};
use module::DataSection;
use project::{DataId, FieldWrite, FieldWrites};
use serde_json::{json, Value};
use uuid::Uuid;

pub fn read(value: &Value) -> Option<DrawingTransaction> {
    serde::Deserialize::deserialize(value).ok()
}

/// The sheet, view, dimension, note or parts list `target` names by `kind`.
pub fn id(target: &Value, kind: &str) -> Option<Uuid> {
    target.get(kind)?.as_str()?.parse().ok()
}

fn of_view(id: Uuid, change: &ViewChange) -> Value {
    let (field, part) = match change {
        ViewChange::SetSource(_) => ("source", None),
        ViewChange::SetDirection(_) => ("direction", None),
        ViewChange::SetPlace(_) => ("place", None),
        ViewChange::SetSide(_) => ("side", None),
        ViewChange::SetGap(_) => ("gap", None),
        ViewChange::SetScale(_) => ("scale", None),
        ViewChange::SetHidden(_) => ("hidden", None),
        ViewChange::SetSmooth(_) => ("smooth", None),
        ViewChange::SetCenters(_) => ("centers", None),
        ViewChange::SetAxes(_) => ("axes", None),
        ViewChange::SetExplosion(_) => ("explosion", None),
        ViewChange::SetPartShown { part, .. } => ("part_shown", Some(part)),
        ViewChange::SetCutLine(_) => ("cut_line", None),
        ViewChange::SetFlipped(_) => ("flipped", None),
        ViewChange::SetPartWhole { part, .. } => ("part_whole", Some(part)),
    };
    let mut target = json!({ "view": id, "field": field });
    if let Some(part) = part {
        target["part"] = json!(part);
    }
    target
}

fn of_sheet(id: Uuid, change: &SheetChange) -> Value {
    let field = match change {
        SheetChange::Rename(_) => "name",
        SheetChange::SetPaper(_) => "paper",
        SheetChange::SetLandscape(_) => "landscape",
        SheetChange::SetScale(_) => "scale",
        SheetChange::SetTitle { field, .. } => {
            return json!({ "sheet": id, "field": "title", "text": field });
        }
    };
    json!({ "sheet": id, "field": field })
}

/// The field `args` sets, `None` for one that adds, removes or moves an object.
fn target(args: &DrawingTransaction) -> Option<Value> {
    Some(match args {
        DrawingTransaction::SetAngle(_) => json!({ "field": "angle" }),
        DrawingTransaction::SetLength(_) => json!({ "field": "length_unit" }),
        DrawingTransaction::EditSheet { id, change } => of_sheet(*id, change),
        DrawingTransaction::EditView { id, change } => of_view(*id, change),
        DrawingTransaction::EditDimension { id, change } => {
            let field = match change {
                DimensionChange::SetMeasures(_) => "measures",
                DimensionChange::SetPlace(_) => "place",
                DimensionChange::SetDecimals(_) => "decimals",
                DimensionChange::SetTolerance(_) => "tolerance",
                DimensionChange::SetText(_) => "text",
            };
            json!({ "dimension": id, "field": field })
        }
        DrawingTransaction::EditNote { id, change } => {
            let field = match change {
                NoteChange::SetText(_) => "text",
                NoteChange::SetPlace(_) => "place",
            };
            json!({ "note": id, "field": field })
        }
        DrawingTransaction::EditPartsTable { id, change } => match change {
            PartsTableChange::SetPlace(_) => json!({ "parts_list": id, "field": "place" }),
            PartsTableChange::SetBalloons(_) => json!({ "parts_list": id, "field": "balloons" }),
            PartsTableChange::PlaceBalloon { number, .. } => {
                json!({ "parts_list": id, "field": "balloon", "number": number })
            }
            // Of a number given twice the later part gets the next free one.
            PartsTableChange::GiveNumbers(_) => return None,
        },
        DrawingTransaction::AddSheet(_)
        | DrawingTransaction::RemoveSheet(_)
        | DrawingTransaction::MoveSheet { .. }
        | DrawingTransaction::AddView { .. }
        | DrawingTransaction::RemoveView(_)
        | DrawingTransaction::AddDimension(_)
        | DrawingTransaction::RemoveDimension(_)
        | DrawingTransaction::AddNote { .. }
        | DrawingTransaction::RemoveNote(_)
        | DrawingTransaction::AddPartsTable(_)
        | DrawingTransaction::RemovePartsTable(_) => return None,
    })
}

fn sheet_holds(sheet: &Sheet, change: &SheetChange) -> SheetChange {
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

/// `None` for a field that only another kind of view has.
fn view_holds(view: &View, change: &ViewChange) -> Option<ViewChange> {
    Some(match (change, &view.shows) {
        (ViewChange::SetScale(_), _) => ViewChange::SetScale(view.scale),
        (ViewChange::SetHidden(_), _) => ViewChange::SetHidden(view.hidden),
        (ViewChange::SetSmooth(_), _) => ViewChange::SetSmooth(view.smooth),
        (ViewChange::SetCenters(_), _) => ViewChange::SetCenters(view.centers),
        (ViewChange::SetAxes(_), _) => ViewChange::SetAxes(view.axes),
        (ViewChange::SetPlace(_), Shows::Model { at, .. } | Shows::Section { at, .. }) => {
            ViewChange::SetPlace(*at)
        }
        (ViewChange::SetSource(_), Shows::Model { source, .. }) => ViewChange::SetSource(*source),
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
        (ViewChange::SetSide(_), Shows::Side { side, .. }) => ViewChange::SetSide(*side),
        (ViewChange::SetGap(_), Shows::Side { gap, .. }) => ViewChange::SetGap(*gap),
        (ViewChange::SetCutLine(_), Shows::Section { cut, .. }) => ViewChange::SetCutLine(cut.line),
        (ViewChange::SetFlipped(_), Shows::Section { cut, .. }) => {
            ViewChange::SetFlipped(cut.flipped)
        }
        (&ViewChange::SetPartWhole { part, .. }, Shows::Section { cut, .. }) => {
            let whole = cut.whole.contains(&part);
            ViewChange::SetPartWhole { part, whole }
        }
        _ => return None,
    })
}

fn dimension_holds(dimension: &Dimension, change: &DimensionChange) -> DimensionChange {
    match change {
        DimensionChange::SetMeasures(_) => {
            DimensionChange::SetMeasures(Box::new(dimension.measures.clone()))
        }
        DimensionChange::SetPlace(_) => DimensionChange::SetPlace(dimension.at),
        DimensionChange::SetDecimals(_) => DimensionChange::SetDecimals(dimension.decimals),
        DimensionChange::SetTolerance(_) => {
            DimensionChange::SetTolerance(dimension.tolerance.clone())
        }
        DimensionChange::SetText(_) => DimensionChange::SetText(dimension.text.clone()),
    }
}

fn note_holds(note: &Note, change: &NoteChange) -> NoteChange {
    match change {
        NoteChange::SetText(_) => NoteChange::SetText(note.text.clone()),
        NoteChange::SetPlace(_) => NoteChange::SetPlace(note.at),
    }
}

fn list_holds(list: &PartsTable, change: &PartsTableChange) -> Option<PartsTableChange> {
    Some(match change {
        PartsTableChange::SetPlace(_) => PartsTableChange::SetPlace(list.at),
        PartsTableChange::SetBalloons(_) => PartsTableChange::SetBalloons(list.balloons),
        &PartsTableChange::PlaceBalloon { number, .. } => {
            let at = list.placed.get(&number).copied();
            PartsTableChange::PlaceBalloon { number, at }
        }
        PartsTableChange::GiveNumbers(_) => return None,
    })
}

/// The change that sets the field of `args` to what it is in `data`, `None` when `data` has no
/// such field.
fn holds(data: &Drawing, args: &DrawingTransaction) -> Option<DrawingTransaction> {
    Some(match args {
        DrawingTransaction::SetAngle(_) => DrawingTransaction::SetAngle(data.angle()),
        DrawingTransaction::SetLength(_) => DrawingTransaction::SetLength(data.length()),
        DrawingTransaction::EditSheet { id, change } => DrawingTransaction::EditSheet {
            id: *id,
            change: sheet_holds(data.sheet(*id)?, change),
        },
        DrawingTransaction::EditView { id, change } => DrawingTransaction::EditView {
            id: *id,
            change: view_holds(data.view(*id)?.1, change)?,
        },
        DrawingTransaction::EditDimension { id, change } => DrawingTransaction::EditDimension {
            id: *id,
            change: dimension_holds(data.dimension(*id)?, change),
        },
        DrawingTransaction::EditNote { id, change } => DrawingTransaction::EditNote {
            id: *id,
            change: note_holds(data.note(*id)?, change),
        },
        DrawingTransaction::EditPartsTable { id, change } => DrawingTransaction::EditPartsTable {
            id: *id,
            change: list_holds(data.parts_table(*id)?, change)?,
        },
        _ => return None,
    })
}

impl FieldWrites for DrawingModule {
    fn field_writes(args: &DrawingTransaction) -> Vec<FieldWrite> {
        let write = target(args).map(|target| FieldWrite {
            target,
            value: json!(args),
        });
        write.into_iter().collect()
    }

    fn write_field(data: &Drawing, target: &Value, value: &Value) -> Option<DrawingTransaction> {
        let args = read(value)?;
        if self::target(&args).as_ref() != Some(target) {
            return None;
        }
        // A drawing leaves out a change it can't hold, such as Iso for a view with a side view.
        let mut written = data.clone();
        written.apply(args.clone());
        (holds(&written, &args)? == args).then_some(args)
    }

    fn field_value(data: &Drawing, _: &Value, written: &Value) -> Option<Value> {
        Some(json!(holds(data, &read(written)?)?))
    }

    /// Another model of a view drops its exploded view, the parts left out and the numbers of its
    /// parts list.
    fn goes_along(target: &Value, args: &DrawingTransaction) -> bool {
        if target.get("field") != Some(&json!("source")) {
            return false;
        }
        let view = id(target, "view");
        match args {
            DrawingTransaction::EditView {
                id,
                change: ViewChange::SetExplosion(_) | ViewChange::SetPartShown { .. },
            } => view == Some(*id),
            DrawingTransaction::AddPartsTable(list) => view == Some(list.view),
            // Whose list it is only the drawing tells.
            DrawingTransaction::EditPartsTable { change, .. } => matches!(
                change,
                PartsTableChange::GiveNumbers(_) | PartsTableChange::PlaceBalloon { .. }
            ),
            _ => false,
        }
    }

    fn write_rest(
        data: &Drawing,
        _: &Value,
        value: &Value,
        along: &[DrawingTransaction],
        chosen: &[FieldWrite],
    ) -> Vec<DrawingTransaction> {
        match read(value) {
            Some(DrawingTransaction::EditView {
                id,
                change: ViewChange::SetSource(source),
            }) => with_model(data, id, source, along, chosen),
            _ => Vec::new(),
        }
    }
}

/// What the branch that gave the view `view` the model `source` set for it, which `along` holds.
fn with_model(
    data: &Drawing,
    view: Uuid,
    source: DataId,
    along: &[DrawingTransaction],
    chosen: &[FieldWrite],
) -> Vec<DrawingTransaction> {
    let mut rest = Vec::new();
    for args in along {
        let (list, changes) = match args {
            DrawingTransaction::AddPartsTable(list) => (list.id, list.came_with()),
            DrawingTransaction::EditPartsTable { id, change } => (*id, vec![change.clone()]),
            _ => {
                rest.push(args.clone());
                continue;
            }
        };
        if data.parts_table(list).is_some_and(|list| list.view == view) {
            let edit = |change| DrawingTransaction::EditPartsTable { id: list, change };
            rest.extend(changes.into_iter().map(edit));
        }
    }
    let of_field = |args: &DrawingTransaction| {
        let field = target(args);
        rest.iter().any(|other| target(other) == field)
    };
    // What somebody chose stays, but an exploded view belongs to one model only.
    let chosen = chosen.iter().filter_map(|write| read(&write.value));
    let chosen = chosen.filter(|args| match args {
        DrawingTransaction::EditView {
            change: ViewChange::SetExplosion(Some(_)),
            ..
        } => rest.contains(args),
        _ => of_field(args),
    });
    let chosen: Vec<_> = chosen.collect();
    rest.extend(chosen);
    if data.seen(view).is_none_or(|(held, _)| held != source) {
        return rest;
    }
    // The model it shows already keeps all of that, but for an exploded view the other branch
    // chose later for its own model.
    let exploded = rest.iter().rev().find_map(|args| match args {
        DrawingTransaction::EditView {
            change: ViewChange::SetExplosion(exploded),
            ..
        } => Some(*exploded),
        _ => None,
    });
    let exploded = exploded.flatten();
    let back = (data.explosion(view) != exploded).then_some(DrawingTransaction::EditView {
        id: view,
        change: ViewChange::SetExplosion(exploded),
    });
    back.into_iter().collect()
}

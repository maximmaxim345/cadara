//! Field edits for one Drawing on the current batch replica. The caller owns
//! the revision, alias bindings, ID allocation and atomic project change.
mod dimensions;
mod layout;
pub(crate) use layout::LayoutWarnings;
mod overall;
pub use dimensions::Projection;
mod picks;
pub use picks::{candidates, overall_source, validate_picks};
mod read;
mod views;

pub use read::read;

use super::wire::drawing_edit::{self as input, Edit, Target};
use crate::layout::{place::fine, SheetChoice};
use crate::PlanError as Error;
use drawing_module::{
    Drawing, DrawingModule, DrawingTransaction as Tx, Finite, LengthUnit, Note, NoteChange, Paper,
    ProjectionAngle, Scale, Sheet, SheetChange, TitleField,
};
use model_cache::{ModelCache, ProjectionBudget};
use module::DataSection;
use project::{DataId, DocumentId, ProjectView};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

pub struct Plan {
    pub data: DataId,
    pub id: Uuid,
    pub writes: Vec<Tx>,
    pub changed_ids: Vec<Uuid>,
    pub result: Value,
}

struct Editor<'a> {
    document: Uuid,
    view: &'a Arc<ProjectView>,
    cache: &'a ModelCache,
    drawing: &'a Drawing,
}

fn open_drawing(view: &ProjectView, document: Uuid) -> Result<(DataId, &Drawing), Error> {
    let data = view
        .open_document(DocumentId::from_uuid(document))
        .ok_or(Error::Stale)?
        .primary();
    let drawing = view
        .open_data_by_id::<DrawingModule>(data)
        .ok_or(Error::Invalid)?
        .persistent;
    Ok((data, drawing))
}

fn id(target: &Target) -> Result<Uuid, Error> {
    target.id().ok_or(Error::Invalid)
}

fn point(sheet: &Sheet, at: [f64; 2]) -> Result<[Finite; 2], Error> {
    if at
        .into_iter()
        .zip(sheet.size())
        .any(|(v, side)| !(0.0..=side).contains(&v))
    {
        return Err(Error::Invalid);
    }
    Ok(at.map(fine))
}

fn scale([paper, model]: [u32; 2]) -> Result<Scale, Error> {
    Scale::new(paper, model).ok_or(Error::Invalid)
}

fn paper(input: input::Paper) -> Paper {
    use input::Standard as S;
    match input {
        input::Paper::Custom {
            width_mm,
            height_mm,
        } => Paper::Custom {
            width: fine(width_mm),
            height: fine(height_mm),
        },
        input::Paper::Standard(standard) => match standard {
            S::A4 => Paper::A4,
            S::A3 => Paper::A3,
            S::A2 => Paper::A2,
            S::A1 => Paper::A1,
            S::A0 => Paper::A0,
            S::AnsiA => Paper::AnsiA,
            S::AnsiB => Paper::AnsiB,
            S::AnsiC => Paper::AnsiC,
            S::AnsiD => Paper::AnsiD,
            S::AnsiE => Paper::AnsiE,
        },
    }
}

fn sheet_changes(drawing: &Drawing, sheet: &Sheet, edit: &Edit) -> Result<Vec<Tx>, Error> {
    let Edit::SetSheet {
        paper: size,
        landscape,
        scale: ratio,
        projection_angle,
        length_unit,
        ..
    } = edit
    else {
        return Err(Error::Invalid);
    };
    let old = SheetChoice::of(drawing, sheet);
    let mut new = old;
    if let Some(size) = size {
        if matches!(old.paper, Paper::Custom { .. }) && matches!(size, input::Paper::Standard(_)) {
            let [w, h] = sheet.size();
            new.landscape = w > h;
        }
        new.paper = paper(*size);
    }
    if let Some(landscape) = landscape {
        if matches!(new.paper, Paper::Custom { .. }) {
            return Err(Error::Invalid);
        }
        new.landscape = *landscape;
    }
    if let Some(ratio) = ratio {
        new.scale = scale(*ratio)?;
    }
    if let Some(angle) = projection_angle {
        new.angle = match angle {
            input::Angle::First => ProjectionAngle::First,
            input::Angle::Third => ProjectionAngle::Third,
        };
    }
    if let Some(unit) = length_unit {
        new.length = match unit {
            input::Length::Mm => LengthUnit::Millimeters,
            input::Length::Inch => LengthUnit::Inches,
        };
    }
    Ok(new.changes(sheet.id, &old, drawing))
}

pub(crate) const fn title_field(field: input::Field) -> TitleField {
    match field {
        input::Field::Title => TitleField::Title,
        input::Field::Number => TitleField::Number,
        input::Field::Author => TitleField::Author,
        input::Field::Date => TitleField::Date,
        input::Field::Material => TitleField::Material,
    }
}

impl Editor<'_> {
    fn edits(
        &self,
        sheet: &Sheet,
        edit: &Edit,
        new_id: Uuid,
        result: &mut Value,
    ) -> Result<(Uuid, Vec<Tx>), Error> {
        let key = sheet.id;
        match edit {
            Edit::SetSheet { .. } => Ok((key, sheet_changes(self.drawing, sheet, edit)?)),
            Edit::SetTitle { field, text, .. } => Ok((
                key,
                vec![Tx::EditSheet {
                    id: key,
                    change: SheetChange::SetTitle {
                        field: title_field(*field),
                        text: text.clone(),
                    },
                }],
            )),
            Edit::AddNote { text, at_mm, .. } => {
                let at = at_mm
                    .map(|p| point(sheet, p))
                    .transpose()?
                    .unwrap_or_else(|| crate::layout::note_place(sheet));
                let note = Note {
                    id: new_id,
                    at,
                    text: text.trim_end_matches('\n').to_owned(),
                };
                Ok((new_id, vec![Tx::AddNote { sheet: key, note }]))
            }
            Edit::EditNote { note, .. } | Edit::DeleteNote { note, .. } => {
                let id = id(note)?;
                let old = sheet
                    .notes()
                    .iter()
                    .find(|n| n.id == id)
                    .ok_or(Error::Stale)?;
                let Edit::EditNote { text, at_mm, .. } = edit else {
                    return Ok((id, vec![Tx::RemoveNote(id)]));
                };
                let mut writes = Vec::new();
                if let Some(text) = text {
                    writes.push(Tx::EditNote {
                        id,
                        change: NoteChange::SetText(text.trim_end_matches('\n').to_owned()),
                    });
                }
                if let Some(at) = at_mm {
                    writes.push(Tx::EditNote {
                        id: old.id,
                        change: NoteChange::SetPlace(point(sheet, *at)?),
                    });
                }
                Ok((id, writes))
            }
            Edit::AddDimension { .. } | Edit::RepickDimension { .. } => {
                if let Some(source) = overall_source(self.view, self.document, edit)? {
                    crate::inspection::complete(self.cache, self.view, source)?;
                }
                let (id, writes, measurement) = self.pick_dimension(sheet, edit, new_id)?;
                *result = measurement;
                Ok((id, writes))
            }
            Edit::EditDimension { dimension, .. }
            | Edit::ConfirmDimension { dimension, .. }
            | Edit::DeleteDimension { dimension, .. } => {
                let id = id(dimension)?;
                let d = sheet
                    .dimensions()
                    .iter()
                    .find(|d| d.id == id)
                    .ok_or(Error::Stale)?;
                if matches!(edit, Edit::DeleteDimension { .. }) {
                    return Ok((id, vec![Tx::RemoveDimension(id)]));
                }
                Ok((id, self.dimension_changes(sheet, d, edit)?))
            }
            Edit::AddBase { .. }
            | Edit::AddSide { .. }
            | Edit::SetExplosion { .. }
            | Edit::EditView { .. }
            | Edit::DeleteView { .. } => self.view_changes(sheet, edit, new_id),
            Edit::StartSheet { .. } | Edit::AddSheet { .. } => Err(Error::Invalid),
        }
    }
}

fn apply_changes(
    drawing: &Drawing,
    target: Uuid,
    changes: Vec<Tx>,
) -> Result<(Drawing, Vec<Tx>, Vec<Uuid>), Error> {
    if changes.len() > design_commands::MAX_OPERATIONS {
        return Err(Error::TooLarge);
    }
    let mut after = drawing.clone();
    let mut writes = Vec::new();
    let mut changed_ids = Vec::new();
    for change in changes {
        let mut next = after.clone();
        next.apply(change.clone());
        if next == after {
            continue;
        }
        let touched = match &change {
            Tx::EditNote { id, .. } | Tx::EditView { id, .. } => *id,
            Tx::AddView { view, .. } => view.id,
            Tx::AddSheet(sheet) => sheet.id,
            _ => target,
        };
        if touched.is_nil() {
            return Err(Error::Invalid);
        }
        if !changed_ids.contains(&touched) {
            changed_ids.push(touched);
        }
        writes.push(change);
        after = next;
    }
    if writes.is_empty() {
        return Err(Error::Invalid);
    }
    Ok((after, writes, changed_ids))
}

/// Plans one edit without changing the project. The caller supplies an ID
/// for creations and uses the same ID when validating the writes.
///
/// # Errors
/// Rejects invalid inputs, stale targets, edits without an effect and incomplete
/// sources for additional sheets, exploded views and overall dimensions.
pub fn plan(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    edit: &Edit,
    new_id: Uuid,
) -> Result<Plan, Error> {
    if !edit.valid() {
        return Err(Error::Invalid);
    }
    let (data, drawing) = open_drawing(view, document)?;
    let editor = Editor {
        document,
        view,
        cache,
        drawing,
    };
    let mut result = json!({});
    let (sheet, target, changes) = if let Some(sheet) = edit.sheet() {
        let sheet = drawing.sheet(id(sheet)?).ok_or(Error::Stale)?;
        let (target, changes) = editor.edits(sheet, edit, new_id, &mut result)?;
        (sheet.id, target, changes)
    } else {
        editor.start(edit, new_id)?
    };
    let (after, writes, mut changed_ids) = apply_changes(drawing, target, changes)?;
    result["document"] = json!(document);
    result["sheet"] = json!(sheet);
    result["id"] = json!(target);
    let updated = after.sheet(sheet).ok_or(Error::Failed)?;
    let current = Editor {
        drawing: &after,
        ..editor
    };
    match edit {
        Edit::SetSheet { .. } => {
            result["paper_mm"] = json!(updated.size());
            result["scale"] = json!([updated.scale.paper, updated.scale.model]);
            result["projection_angle"] = json!(read::angle(after.angle()));
            result["length_unit"] = json!(read::unit(after.length()));
        }
        Edit::EditNote { .. } | Edit::AddNote { .. } => {
            result["at_mm"] = json!(after.note(target).ok_or(Error::Failed)?.at.map(Finite::get));
        }
        Edit::StartSheet { .. } => {
            result["view"] = json!(updated.views().first().ok_or(Error::Failed)?.id);
        }
        Edit::AddSheet {
            source_document, ..
        } => {
            result["view"] = json!(current.fitted_base(updated)?);
            result["source_document"] = json!(source_document);
            result["name"] = json!(updated.name);
        }
        Edit::SetExplosion {
            source_document, ..
        } => {
            current.check_base(after.view(target).ok_or(Error::Failed)?.1)?;
            result["source_document"] = json!(source_document);
            result["explosion"] = json!(after.explosion(target));
        }
        Edit::EditView {
            explosion: Some(input::Explosion::Id(_)),
            ..
        } => {
            current.check_base(after.view(target).ok_or(Error::Failed)?.1)?;
        }
        Edit::AddBase { .. } => {
            let (_, view) = after.view(target).ok_or(Error::Failed)?;
            if let drawing_module::Shows::Model { at, .. } = view.shows {
                result["at_mm"] = json!(at.map(Finite::get));
            }
        }
        Edit::DeleteView { .. } => {
            let old = drawing.sheet(sheet).ok_or(Error::Failed)?;
            let removed = old
                .views()
                .iter()
                .filter(|v| after.view(v.id).is_none())
                .map(|v| v.id)
                .chain(
                    old.dimensions()
                        .iter()
                        .filter(|d| after.dimension(d.id).is_none())
                        .map(|d| d.id),
                );
            changed_ids = removed.collect();
            if changed_ids.len() > design_commands::MAX_OPERATIONS {
                return Err(Error::TooLarge);
            }
            result["removed_ids"] = json!(changed_ids);
        }
        _ => {}
    }
    Ok(Plan {
        data,
        id: target,
        writes,
        changed_ids,
        result,
    })
}

/// Project a saved view using the sheet scale, orientation and explosion.
///
/// # Errors
/// Returns an error if the document, view or its model cannot be resolved.
pub fn projection(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    id: Uuid,
) -> Result<Projection, Error> {
    let mut remaining = usize::MAX;
    let mut budget = ProjectionBudget::UNLIMITED;
    projection_bounded(view, cache, document, id, &mut budget, &mut remaining)
}

/// Charge a saved view to a shared budget for input, projection work and
/// retained line segments.
///
/// # Errors
/// As for [`projection`], also refusing a view that exhausts the projection
/// budget or exceeds the `remaining` segments.
pub fn projection_bounded(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    id: Uuid,
    budget: &mut ProjectionBudget,
    remaining: &mut usize,
) -> Result<Projection, Error> {
    let (_, drawing) = open_drawing(view, document)?;
    let (_, saved) = drawing.view(id).ok_or(Error::Stale)?;
    Editor {
        document,
        view,
        cache,
        drawing,
    }
    .project_bounded(saved, budget, remaining)
}

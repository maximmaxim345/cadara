//! Field edits for one Drawing on the current batch replica. The caller owns
//! the revision, alias bindings, ID allocation and atomic project change.
pub(crate) mod dimensions;
mod layout;
pub(crate) use layout::LayoutWarnings;
mod overall;
mod parts;
pub use dimensions::Projection;
pub use parts::{gives_free_numbers, parts_lists, Listed};
mod picks;
pub use picks::{candidates, overall_source, validate_picks};
mod read;
mod views;
pub(crate) use views::cut;

pub use read::read;

use super::wire::drawing_edit::{self as input, Edit, Target};
use crate::input;
use crate::PlanError as Error;
use design_commands::Limit;
use drawing_module::tool::{
    self,
    place::{fine, note_place},
    DrawingTool, NoteEdit, Refusal, SheetChoice, Writes,
};
use drawing_module::{
    Drawing, DrawingModule, DrawingTransaction as Tx, Finite, LengthUnit, Note, Paper,
    ProjectionAngle, Scale, Sheet, TitleField,
};
use model_cache::{ModelCache, ProjectionBudget};
use module::DataSection;
use project::{DataId, DocumentId, ProjectView};
use serde_json::{json, Value};
use std::sync::Arc;
use texts::untranslated;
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
        .ok_or_else(|| input(crate::commands::NO_DRAWING))?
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
        return Err(input(untranslated("at_mm lies outside of the sheet. It counts from its lower left corner, and inspect items lists paper_mm of each sheet.")));
    }
    Ok(at.map(fine))
}

/// How a command answers what the drawing refuses, in the words of the dialogs.
fn refused(why: Refusal) -> Error {
    match why {
        Refusal::Gone => Error::Stale,
        Refusal::Taken
        | Refusal::NameTaken
        | Refusal::NoName
        | Refusal::NoShape
        | Refusal::NotBuilt
        | Refusal::NoSource
        | Refusal::SourceGone
        | Refusal::NoSheet
        | Refusal::NoView
        | Refusal::NoBaseView
        | Refusal::Iso
        | Refusal::OnlyIso
        | Refusal::HasSides
        | Refusal::OtherKind
        | Refusal::PaperSide
        | Refusal::Scale
        | Refusal::LongTitle
        | Refusal::NoText
        | Refusal::LongOwnText => Error::Input(why.text().to_owned()),
        // What no schema tells.
        Refusal::HasPartsTable
        | Refusal::NoParts
        | Refusal::Deviation
        | Refusal::DeviationDigits
        | Refusal::Limits
        | Refusal::Fit
        | Refusal::FitKind
        | Refusal::ToleranceOfText
        | Refusal::NoOwnText
        | Refusal::HiddenLetters
        | Refusal::NoCut
        | Refusal::NoLine
        | Refusal::CutsNothing
        | Refusal::NothingLeft => Error::Design(why.text().to_owned()),
    }
}

fn scale([paper, model]: [u32; 2]) -> Result<Scale, Error> {
    tool::scale(paper, model).map_err(refused)
}

fn paper(input: input::Paper) -> Result<Paper, Error> {
    use input::Standard as S;
    Ok(match input {
        input::Paper::Custom {
            width_mm,
            height_mm,
        } => Paper::Custom {
            width: tool::paper_side(width_mm).map_err(refused)?,
            height: tool::paper_side(height_mm).map_err(refused)?,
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
    })
}

fn sheet_changes(drawing: &Drawing, sheet: &Sheet, edit: &Edit) -> Result<Writes, Error> {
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
        new = new.on(paper(*size)?);
    }
    if let Some(landscape) = landscape {
        if matches!(new.paper, Paper::Custom { .. }) {
            return Err(input(untranslated(
                "landscape turns a standard size. For a custom size give its width and height.",
            )));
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
    DrawingTool::new(drawing)
        .set_sheet(sheet.id, &old, &new)
        .map_err(refused)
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

impl<'a> Editor<'a> {
    const fn tool(&self) -> DrawingTool<'a> {
        DrawingTool::new(self.drawing)
    }

    fn edits(
        &self,
        sheet: &Sheet,
        edit: &Edit,
        new_id: Uuid,
        result: &mut Value,
    ) -> Result<(Uuid, Writes), Error> {
        let key = sheet.id;
        let tool = self.tool();
        match edit {
            Edit::SetSheet { .. } => Ok((key, sheet_changes(self.drawing, sheet, edit)?)),
            Edit::SetTitle { field, text, .. } => {
                let writes = tool.set_title(key, title_field(*field), text.clone());
                Ok((key, writes.map_err(refused)?))
            }
            Edit::RenameSheet { name, .. } => {
                Ok((key, tool.rename_sheet(key, name).map_err(refused)?))
            }
            Edit::MoveSheet { position, .. } => {
                let place = position.checked_sub(1).ok_or(Error::Invalid)?;
                if place >= self.drawing.sheets().len() {
                    return Err(input(untranslated(
                        "position lies past the last sheet. The first sheet is 1.",
                    )));
                }
                Ok((key, tool.move_sheet(key, place).map_err(refused)?))
            }
            Edit::AddNote { text, at_mm, .. } => {
                let at = at_mm
                    .map(|p| point(sheet, p))
                    .transpose()?
                    .unwrap_or_else(|| note_place(sheet));
                let note = Note {
                    id: new_id,
                    at,
                    text: text.clone(),
                };
                Ok((new_id, tool.add_note(key, note).map_err(refused)?))
            }
            Edit::EditNote { note, .. } | Edit::DeleteNote { note, .. } => {
                let id = id(note)?;
                if !sheet.notes().iter().any(|note| note.id == id) {
                    return Err(Error::Stale);
                }
                let writes = if let Edit::EditNote { text, at_mm, .. } = edit {
                    let edit = NoteEdit {
                        text: text.clone(),
                        at: at_mm.map(|at| point(sheet, at)).transpose()?,
                    };
                    tool.edit_note(id, edit)
                } else {
                    tool.remove_note(id)
                };
                Ok((id, writes.map_err(refused)?))
            }
            Edit::AddPartsList { .. }
            | Edit::EditPartsList { .. }
            | Edit::DeletePartsList { .. } => self.parts_list_changes(sheet, edit, new_id),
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
                    return Ok((id, tool.remove_dimension(id).map_err(refused)?));
                }
                Ok((id, self.dimension_changes(sheet, d, edit)?))
            }
            Edit::AddBase { .. }
            | Edit::AddSide { .. }
            | Edit::AddSection { .. }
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
    changes: Writes,
) -> Result<(Drawing, Vec<Tx>, Vec<Uuid>), Error> {
    let count = changes.iter().count();
    if count > design_commands::MAX_OPERATIONS {
        let what = untranslated("Changes to a drawing by one operation");
        return Err(Limit::new(what, design_commands::MAX_OPERATIONS as u64, count as u64).into());
    }
    let mut after = drawing.clone();
    let mut writes = Vec::new();
    let mut changed_ids = Vec::new();
    for change in tool::changes(changes) {
        let mut next = after.clone();
        next.apply(change.clone());
        if next == after {
            continue;
        }
        let touched = match &change {
            Tx::EditNote { id, .. } | Tx::EditView { id, .. } | Tx::EditPartsTable { id, .. } => {
                *id
            }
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
        return Err(Error::Unchanged(untranslated(
            "Nothing changed, the drawing already is as asked.",
        )));
    }
    Ok((after, writes, changed_ids))
}

/// The views, dimensions and parts lists of `old` that `after` lacks.
fn removed(old: &Sheet, after: &Drawing) -> Vec<Uuid> {
    let views = old.views().iter().map(|view| view.id);
    let dimensions = old.dimensions().iter().map(|dimension| dimension.id);
    let lists = old.parts_tables().iter().map(|list| list.id);
    (views.filter(|id| after.view(*id).is_none()))
        .chain(dimensions.filter(|id| after.dimension(*id).is_none()))
        .chain(lists.filter(|id| after.parts_table(*id).is_none()))
        .collect()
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
    if let Some(removed) = receipt(&current, drawing, updated, target, edit, &mut result)? {
        changed_ids = removed;
    }
    Ok(Plan {
        data,
        id: target,
        writes,
        changed_ids,
        result,
    })
}

/// Adds what the command names of the sheet after it, and returns what a deleted view took along.
fn receipt(
    current: &Editor<'_>,
    before: &Drawing,
    updated: &Sheet,
    target: Uuid,
    edit: &Edit,
    result: &mut Value,
) -> Result<Option<Vec<Uuid>>, Error> {
    let after = current.drawing;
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
        Edit::AddPartsList { .. } | Edit::EditPartsList { .. } => {
            let list = after.parts_table(target).ok_or(Error::Failed)?;
            read::list_fields(result, &current.listed(updated, list)?);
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
        Edit::RenameSheet { .. } => result["name"] = json!(updated.name),
        Edit::MoveSheet { .. } => {
            let order = after.sheets().iter().map(|sheet| sheet.id);
            result["sheets"] = json!(order.collect::<Vec<_>>());
        }
        Edit::SetExplosion {
            source_document, ..
        } => {
            current.check_base(after.view(target).ok_or(Error::Failed)?.1)?;
            result["source_document"] = json!(source_document);
            result["explosion"] = json!(after.explosion(target));
        }
        Edit::AddSection { .. } => {
            let (_, view) = after.view(target).ok_or(Error::Failed)?;
            result["letter"] = json!(view.section().map(|(letter, _)| letter));
            if let drawing_module::Shows::Section { at, .. } = view.shows {
                result["at_mm"] = json!(at.map(Finite::get));
            }
        }
        Edit::EditView {
            line_mm,
            flip,
            whole,
            ..
        } if line_mm.is_some() || flip.is_some() || whole.is_some() => {
            // Refused when it crosses nothing.
            current.project(after.view(target).ok_or(Error::Failed)?.1)?;
        }
        Edit::EditView {
            explosion,
            left_out,
            ..
        } => {
            let apart = matches!(explosion, Some(input::Explosion::Id(_)));
            if apart || left_out.as_ref().is_some_and(|parts| !parts.is_empty()) {
                current.check_base(after.view(target).ok_or(Error::Failed)?.1)?;
            }
            if left_out.is_some() {
                result["left_out"] = json!(after.left_out(target));
            }
        }
        Edit::AddBase { .. } => {
            let (_, view) = after.view(target).ok_or(Error::Failed)?;
            if let drawing_module::Shows::Model { at, .. } = view.shows {
                result["at_mm"] = json!(at.map(Finite::get));
            }
        }
        Edit::DeleteView { .. } => {
            let gone = removed(before.sheet(updated.id).ok_or(Error::Failed)?, after);
            let most = design_commands::MAX_OPERATIONS;
            if gone.len() > most {
                let what = untranslated("Items on a deleted view");
                return Err(Limit::new(what, most as u64, gone.len() as u64).into());
            }
            result["removed_ids"] = json!(gone);
            return Ok(Some(gone));
        }
        _ => {}
    }
    Ok(None)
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

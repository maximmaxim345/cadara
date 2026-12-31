//! Dimensions and notes on a sheet.

use super::{written, DrawingTool, Refusal, Writes};
use crate::{
    Dimension, DimensionChange, DrawingTransaction, Finite, Measures, Note, NoteChange, Sheet,
};
use uuid::Uuid;

/// The lines a dialog and a command offer a note. Like the digits they offer a dimension it is no
/// rule of a drawing, which shows a note of more lines as well, so the tool takes one.
pub const NOTE_LINES: usize = 8;

/// The fields of a dimension to set, the others stay.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DimensionEdit {
    pub measures: Option<Measures>,
    pub at: Option<[Finite; 2]>,
    /// `Some(None)` for the usual digits.
    pub decimals: Option<Option<u8>>,
}

/// The fields of a note to set, the others stay.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NoteEdit {
    pub text: Option<String>,
    pub at: Option<[Finite; 2]>,
}

impl DrawingTool<'_> {
    /// Whether `sheet` has a view to measure in.
    ///
    /// # Errors
    /// Returns [`Refusal::NoView`] for `None` and a sheet without views.
    pub fn check_measurable(sheet: Option<&Sheet>) -> Result<(), Refusal> {
        (sheet.is_some_and(|sheet| !sheet.views().is_empty()))
            .then_some(())
            .ok_or(Refusal::NoView)
    }

    /// Adds `dimension` to the sheet of its view.
    ///
    /// # Errors
    /// Refuses an id in use and a view that is gone.
    pub fn add_dimension(&self, dimension: Dimension) -> Result<Writes, Refusal> {
        self.check_unused(dimension.id)?;
        self.drawing.view(dimension.view).ok_or(Refusal::Gone)?;
        let add = DrawingTransaction::AddDimension(Box::new(dimension));
        Ok(written([add]))
    }

    /// Sets the fields of `edit` of the dimension `id`.
    ///
    /// # Errors
    /// Returns [`Refusal::Gone`] without that dimension.
    pub fn edit_dimension(&self, id: Uuid, edit: DimensionEdit) -> Result<Writes, Refusal> {
        self.drawing.dimension(id).ok_or(Refusal::Gone)?;
        let DimensionEdit {
            measures,
            at,
            decimals,
        } = edit;
        let changes = (measures.map(|new| DimensionChange::SetMeasures(Box::new(new))))
            .into_iter()
            .chain(at.map(DimensionChange::SetPlace))
            .chain(decimals.map(DimensionChange::SetDecimals));
        Ok(written(changes.map(|change| {
            DrawingTransaction::EditDimension { id, change }
        })))
    }

    /// # Errors
    /// Returns [`Refusal::Gone`] without that dimension.
    pub fn remove_dimension(&self, id: Uuid) -> Result<Writes, Refusal> {
        self.drawing.dimension(id).ok_or(Refusal::Gone)?;
        Ok(written([DrawingTransaction::RemoveDimension(id)]))
    }

    /// Adds `note` to `sheet`, without the empty lines at its end.
    ///
    /// # Errors
    /// Refuses an id in use, a sheet that is gone and a note without words.
    pub fn add_note(&self, sheet: Uuid, mut note: Note) -> Result<Writes, Refusal> {
        self.check_unused(note.id)?;
        self.sheet(sheet)?;
        note.text = self.note_text(&note.text)?;
        Ok(written([DrawingTransaction::AddNote { sheet, note }]))
    }

    /// Sets the fields of `edit` of the note `id`.
    ///
    /// # Errors
    /// Refuses a note that is gone and a text without words.
    pub fn edit_note(&self, id: Uuid, edit: NoteEdit) -> Result<Writes, Refusal> {
        self.drawing.note(id).ok_or(Refusal::Gone)?;
        let text = edit.text.map(|text| self.note_text(&text)).transpose()?;
        let changes = (text.map(NoteChange::SetText).into_iter())
            .chain(edit.at.map(NoteChange::SetPlace))
            .map(|change| DrawingTransaction::EditNote { id, change });
        Ok(written(changes))
    }

    /// # Errors
    /// Returns [`Refusal::Gone`] without that note.
    pub fn remove_note(&self, id: Uuid) -> Result<Writes, Refusal> {
        self.drawing.note(id).ok_or(Refusal::Gone)?;
        Ok(written([DrawingTransaction::RemoveNote(id)]))
    }

    fn note_text(&self, text: &str) -> Result<String, Refusal> {
        if text.trim().is_empty() && !self.unfinished {
            return Err(Refusal::NoText);
        }
        Ok(text.trim_end_matches('\n').to_owned())
    }
}

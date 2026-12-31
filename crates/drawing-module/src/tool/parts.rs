//! The parts list of an assembly on a sheet.

use super::{written, DrawingTool, Refusal, Writes};
use crate::{DrawingTransaction, Finite, Part, PartsTable, PartsTableChange, Shows};
use std::collections::BTreeMap;
use uuid::Uuid;

/// The fields of a parts list to set, the others stay.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PartsTableEdit {
    /// `Some(None)` puts it back on the title block.
    pub at: Option<Option<[Finite; 2]>>,
    pub balloons: Option<bool>,
    /// The places of the circles of some numbers, `None` for the one each finds itself.
    pub placed: BTreeMap<u32, Option<[Finite; 2]>>,
}

impl DrawingTool<'_> {
    /// The view of a model whose parts a list started at the view `id` shows: itself, or the one it
    /// is a side or a section of.
    ///
    /// # Errors
    /// Returns [`Refusal::Gone`] without that view.
    pub fn listed_view(&self, id: Uuid) -> Result<Uuid, Refusal> {
        let (_, mut view) = self.drawing.view(id).ok_or(Refusal::Gone)?;
        while let Some(of) = view.parent() {
            view = self.drawing.view(of).ok_or(Refusal::Gone)?.1;
        }
        Ok(view.id)
    }

    /// Adds the list `id` of `parts`, those of the assembly the view `of` shows, in their order
    /// there, with their numbers and the fields of `edit`.
    ///
    /// # Errors
    /// Refuses an id in use, a view that is gone, that shows no parts or that has a list.
    pub fn add_parts_table(
        &self,
        id: Uuid,
        of: Uuid,
        edit: &PartsTableEdit,
        parts: &[Part],
    ) -> Result<Writes, Refusal> {
        self.check_unused(id)?;
        let view = self.listed_view(of)?;
        if self.drawing.parts_table_of(view).is_some() {
            return Err(Refusal::HasPartsTable);
        }
        if parts.is_empty() {
            return Err(Refusal::NoParts);
        }
        let mut table = PartsTable::new(id, view);
        table.at = edit.at.flatten();
        table.balloons = edit.balloons.unwrap_or(true);
        table.numbers = table.unsaved(parts);
        let placed = edit.placed.iter();
        table.placed = placed
            .filter_map(|(number, at)| Some((*number, (*at)?)))
            .collect();
        let add = DrawingTransaction::AddPartsTable(Box::new(table));
        Ok(written([add]))
    }

    /// Sets the fields of `edit` of the parts list `id`, and saves the numbers of `parts`, those of
    /// its assembly now, that got one since. Without a field it does only that.
    ///
    /// # Errors
    /// Refuses a list that is gone and the circle of a number it never gave.
    pub fn edit_parts_table(
        &self,
        id: Uuid,
        edit: PartsTableEdit,
        parts: &[Part],
    ) -> Result<Writes, Refusal> {
        let table = self.drawing.parts_table(id).ok_or(Refusal::Gone)?;
        let new = table.unsaved(parts);
        let PartsTableEdit {
            at,
            balloons,
            placed,
        } = edit;
        let is_given = |number: &u32| {
            let mut given = table.numbers.iter().chain(&new);
            given.any(|given| given.number == *number)
        };
        if !placed.keys().all(is_given) {
            return Err(Refusal::Gone);
        }
        let new = (!new.is_empty()).then_some(PartsTableChange::GiveNumbers(new));
        let placed =
            (placed.into_iter()).map(|(number, at)| PartsTableChange::PlaceBalloon { number, at });
        let changes = (new.into_iter())
            .chain(at.map(PartsTableChange::SetPlace))
            .chain(balloons.map(PartsTableChange::SetBalloons))
            .chain(placed);
        Ok(written(changes.map(|change| {
            DrawingTransaction::EditPartsTable { id, change }
        })))
    }

    /// # Errors
    /// Returns [`Refusal::Gone`] without that list.
    pub fn remove_parts_table(&self, id: Uuid) -> Result<Writes, Refusal> {
        self.drawing.parts_table(id).ok_or(Refusal::Gone)?;
        Ok(written([DrawingTransaction::RemovePartsTable(id)]))
    }

    /// Whether the view `id` can have a parts list, as far as the drawing tells.
    ///
    /// # Errors
    /// Refuses a view that is gone and one that has a list.
    pub fn check_listable(&self, id: Uuid) -> Result<Uuid, Refusal> {
        let view = self.listed_view(id)?;
        let (_, shown) = self.drawing.view(view).ok_or(Refusal::Gone)?;
        if !matches!(shown.shows, Shows::Model { .. }) {
            return Err(Refusal::Gone);
        }
        match self.drawing.parts_table_of(view) {
            Some(_) => Err(Refusal::HasPartsTable),
            None => Ok(view),
        }
    }
}

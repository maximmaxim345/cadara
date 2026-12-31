//! The persistent data of a drawing.

use crate::{
    Dimension, Direction, DrawingTransaction, Note, Scale, Sheet, Shows, View, ViewChange,
};
use module::DataSection;
use project::DataId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drawing {
    angle: ProjectionAngle,
    length: LengthUnit,
    sheets: Vec<Sheet>,
}

/// On which side of a view its side views lie.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectionAngle {
    /// Across from the side they show: the view from the right lies on the left.
    #[default]
    First,
    /// On the side they show.
    Third,
}

/// The unit lengths are written in. The drawing stores millimeters either way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LengthUnit {
    #[default]
    Millimeters,
    Inches,
}

impl Drawing {
    #[must_use]
    pub const fn angle(&self) -> ProjectionAngle {
        self.angle
    }

    #[must_use]
    pub const fn length(&self) -> LengthUnit {
        self.length
    }

    /// In their order, a new one last.
    #[must_use]
    pub fn sheets(&self) -> &[Sheet] {
        &self.sheets
    }

    #[must_use]
    pub fn sheet(&self, id: Uuid) -> Option<&Sheet> {
        self.sheets.iter().find(|sheet| sheet.id == id)
    }

    /// The view `id` with the sheet it lies on.
    #[must_use]
    pub fn view(&self, id: Uuid) -> Option<(&Sheet, &View)> {
        self.sheets.iter().find_map(|sheet| {
            let view = sheet.views.iter().find(|view| view.id == id)?;
            Some((sheet, view))
        })
    }

    #[must_use]
    pub fn dimension(&self, id: Uuid) -> Option<&Dimension> {
        let mut dimensions = self.sheets.iter().flat_map(|sheet| &sheet.dimensions);
        dimensions.find(|dimension| dimension.id == id)
    }

    #[must_use]
    pub fn note(&self, id: Uuid) -> Option<&Note> {
        let mut notes = self.sheets.iter().flat_map(|sheet| &sheet.notes);
        notes.find(|note| note.id == id)
    }

    /// The scale the view `id` is drawn at.
    #[must_use]
    pub fn scale_of(&self, id: Uuid) -> Option<Scale> {
        let (sheet, mut view) = self.view(id)?;
        loop {
            match (view.scale, view.side_of()) {
                (Some(scale), _) => return Some(scale),
                (None, Some(of)) => view = self.view(of)?.1,
                (None, None) => return Some(sheet.scale),
            }
        }
    }

    /// The exploded view the view `id` shows its assembly as, that of the view it is a side of.
    #[must_use]
    pub fn explosion(&self, id: Uuid) -> Option<Uuid> {
        let (_, mut view) = self.view(id)?;
        loop {
            match view.shows {
                Shows::Model { explosion, .. } => return explosion,
                Shows::Side { of, .. } => view = self.view(of)?.1,
            }
        }
    }

    /// The instances the view `id` leaves out of its assembly, those of the view it is a side of.
    #[must_use]
    pub fn left_out(&self, id: Uuid) -> &BTreeSet<Uuid> {
        static NONE: BTreeSet<Uuid> = BTreeSet::new();
        let mut view = self.view(id);
        loop {
            match view.map(|(_, view)| &view.shows) {
                Some(Shows::Model { left_out, .. }) => return left_out,
                Some(Shows::Side { of, .. }) => view = self.view(*of),
                None => return &NONE,
            }
        }
    }

    /// The parts and assemblies its views show, each once.
    #[must_use]
    pub fn sources(&self) -> Vec<DataId> {
        let mut sources = Vec::new();
        for view in self.sheets.iter().flat_map(|sheet| &sheet.views) {
            if let Shows::Model { source, .. } = view.shows {
                if !sources.contains(&source) {
                    sources.push(source);
                }
            }
        }
        sources
    }

    /// Points the views of data of `map` at their copies.
    pub(crate) fn remap(&mut self, map: &std::collections::HashMap<DataId, DataId>) {
        for view in self.sheets.iter_mut().flat_map(|sheet| &mut sheet.views) {
            if let Shows::Model { source, .. } = &mut view.shows {
                if let Some(copy) = map.get(source) {
                    *source = *copy;
                }
            }
        }
    }

    /// The transactions that make this drawing of an empty one.
    pub(crate) fn writes(&self) -> Vec<DrawingTransaction> {
        // Named field by field, so a new field can't be left out of the copy.
        let Self {
            angle,
            length,
            sheets,
        } = self;
        let start = Self::default();
        let settings = [
            (*angle != start.angle).then_some(DrawingTransaction::SetAngle(*angle)),
            (*length != start.length).then_some(DrawingTransaction::SetLength(*length)),
        ];
        let sheets = sheets.iter().cloned().map(DrawingTransaction::AddSheet);
        settings.into_iter().flatten().chain(sheets).collect()
    }

    fn add_sheet(&mut self, mut sheet: Sheet) {
        if self.sheet(sheet.id).is_some() || !sheet.paper.is_valid() {
            return;
        }
        let id = sheet.id;
        let views = std::mem::take(&mut sheet.views);
        let dimensions = std::mem::take(&mut sheet.dimensions);
        let notes = std::mem::take(&mut sheet.notes);
        self.sheets.push(sheet);
        for view in views {
            self.add_view(id, view);
        }
        for dimension in dimensions {
            self.add_dimension(dimension);
        }
        for note in notes {
            self.add_note(id, note);
        }
    }

    fn move_sheet(&mut self, id: Uuid, before: Option<Uuid>) {
        let place = |id| self.sheets.iter().position(|sheet| sheet.id == id);
        let to = before.map_or(Some(self.sheets.len()), place);
        let (Some(from), Some(to)) = (place(id), to) else {
            return;
        };
        if from < to {
            self.sheets[from..to].rotate_left(1);
        } else {
            self.sheets[to..=from].rotate_right(1);
        }
    }

    fn add_dimension(&mut self, dimension: Dimension) {
        if self.dimension(dimension.id).is_some() {
            return;
        }
        let holds = |sheet: &&mut Sheet| sheet.views.iter().any(|view| view.id == dimension.view);
        if let Some(sheet) = self.sheets.iter_mut().find(holds) {
            sheet.dimensions.push(dimension);
        }
    }

    fn add_note(&mut self, sheet: Uuid, note: Note) {
        if self.note(note.id).is_none() {
            if let Some(sheet) = self.sheets.iter_mut().find(|s| s.id == sheet) {
                sheet.notes.push(note);
            }
        }
    }

    fn add_view(&mut self, sheet: Uuid, view: View) {
        if self.view(view.id).is_some() {
            return;
        }
        if let Some(sheet) = self.sheets.iter_mut().find(|s| s.id == sheet) {
            // A view is only ever the side of an older one, so sides never form a loop.
            let has_sides = |of| sheet.views.iter().any(|v| v.id == of && !v.is_iso());
            if view.side_of().is_none_or(has_sides) {
                sheet.views.push(view);
            }
        }
    }

    fn edit_view(&mut self, id: Uuid, change: ViewChange) {
        let to_iso = matches!(change, ViewChange::SetDirection(Direction::Iso));
        let mut views = self.sheets.iter().flat_map(|s| &s.views);
        // An Iso view has no sides, so one that has some stays as it is.
        if to_iso && views.any(|v| v.side_of() == Some(id)) {
            return;
        }
        let mut views = self.sheets.iter_mut().flat_map(|s| &mut s.views);
        if let Some(view) = views.find(|v| v.id == id) {
            change.apply(view);
        }
    }

    fn remove_view(&mut self, id: Uuid) {
        let mut gone = vec![id];
        for sheet in &mut self.sheets {
            // Sides come after the view they belong to, so one pass finds them all.
            sheet.views.retain(|view| {
                let goes = view.id == id || view.side_of().is_some_and(|of| gone.contains(&of));
                if goes {
                    gone.push(view.id);
                }
                !goes
            });
            (sheet.dimensions).retain(|dimension| !gone.contains(&dimension.view));
        }
    }
}

impl DataSection for Drawing {
    type Args = DrawingTransaction;

    fn apply(&mut self, args: Self::Args) {
        match args {
            DrawingTransaction::SetAngle(angle) => self.angle = angle,
            DrawingTransaction::SetLength(length) => self.length = length,
            DrawingTransaction::AddSheet(sheet) => self.add_sheet(sheet),
            DrawingTransaction::EditSheet { id, change } => {
                if let Some(sheet) = self.sheets.iter_mut().find(|s| s.id == id) {
                    change.apply(sheet);
                }
            }
            DrawingTransaction::RemoveSheet(id) => self.sheets.retain(|s| s.id != id),
            DrawingTransaction::MoveSheet { id, before } => self.move_sheet(id, before),
            DrawingTransaction::AddView { sheet, view } => self.add_view(sheet, view),
            DrawingTransaction::EditView { id, change } => self.edit_view(id, change),
            DrawingTransaction::RemoveView(id) => self.remove_view(id),
            DrawingTransaction::AddDimension(dimension) => self.add_dimension(*dimension),
            DrawingTransaction::EditDimension { id, change } => {
                let mut dimensions = self.sheets.iter_mut().flat_map(|s| &mut s.dimensions);
                if let Some(dimension) = dimensions.find(|d| d.id == id) {
                    change.apply(dimension);
                }
            }
            DrawingTransaction::RemoveDimension(id) => {
                for sheet in &mut self.sheets {
                    sheet.dimensions.retain(|dimension| dimension.id != id);
                }
            }
            DrawingTransaction::AddNote { sheet, note } => self.add_note(sheet, note),
            DrawingTransaction::EditNote { id, change } => {
                let mut notes = self.sheets.iter_mut().flat_map(|s| &mut s.notes);
                if let Some(note) = notes.find(|note| note.id == id) {
                    change.apply(note);
                }
            }
            DrawingTransaction::RemoveNote(id) => {
                for sheet in &mut self.sheets {
                    sheet.notes.retain(|note| note.id != id);
                }
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        args.name().into()
    }
}

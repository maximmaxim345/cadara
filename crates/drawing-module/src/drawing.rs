//! The persistent data of a drawing.

use crate::number::is_near_paper;
use crate::{
    Dimension, Direction, DrawingTransaction, Note, PartsTable, Scale, Sheet, Shows, Tolerance,
    View, ViewChange,
};
use module::DataSection;
use project::DataId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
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

impl LengthUnit {
    /// Whether the usual four or six decimals would print two length limits alike.
    #[must_use]
    pub fn merges_limits(self, upper: f64, lower: f64) -> bool {
        // Most pairs are farther apart than one last place in either unit.
        if (upper - lower).abs() > 0.0001 {
            return false;
        }
        let rounded = |off: f64| match self {
            Self::Millimeters => format!("{off:.4}"),
            Self::Inches => format!("{:.6}", off / 25.4),
        };
        rounded(upper) == rounded(lower)
    }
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

    /// The first dimension whose two limits would read alike in `unit`, on any sheet.
    #[must_use]
    pub fn equal_limits(&self, unit: LengthUnit) -> Option<(&Sheet, usize)> {
        self.sheets().iter().find_map(|sheet| {
            let at = sheet.dimensions().iter().position(|dimension| {
                let Some(Tolerance::Limits { upper, lower }) = dimension.applied_tolerance() else {
                    return false;
                };
                !dimension.measures.is_angle() && unit.merges_limits(upper.get(), lower.get())
            })?;
            Some((sheet, at))
        })
    }

    #[must_use]
    pub fn sheet(&self, id: Uuid) -> Option<&Sheet> {
        self.sheets.iter().find(|sheet| sheet.id == id)
    }

    /// The sheet `id`, or the one with the view, dimension, note or parts list of that id.
    #[must_use]
    pub fn sheet_with(&self, id: Uuid) -> Option<&Sheet> {
        self.sheets.iter().find(|sheet| {
            sheet.id == id
                || sheet.views.iter().any(|view| view.id == id)
                || sheet.dimensions.iter().any(|dimension| dimension.id == id)
                || sheet.notes.iter().any(|note| note.id == id)
                || sheet.parts_tables.iter().any(|table| table.id == id)
        })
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

    #[must_use]
    pub fn parts_table(&self, id: Uuid) -> Option<&PartsTable> {
        let mut tables = self.sheets.iter().flat_map(|sheet| &sheet.parts_tables);
        tables.find(|table| table.id == id)
    }

    /// The parts list of the view `view` itself, not of one it belongs to.
    #[must_use]
    pub fn parts_table_of(&self, view: Uuid) -> Option<&PartsTable> {
        let mut tables = self.sheets.iter().flat_map(|sheet| &sheet.parts_tables);
        tables.find(|table| table.view == view)
    }

    /// The scale the view `id` is drawn at.
    #[must_use]
    pub fn scale_of(&self, id: Uuid) -> Option<Scale> {
        let (sheet, mut view) = self.view(id)?;
        loop {
            match (view.scale, view.parent()) {
                (Some(scale), _) => return Some(scale),
                (None, Some(of)) => view = self.view(of)?.1,
                (None, None) => return Some(sheet.scale),
            }
        }
    }

    /// The exploded view the view `id` shows its assembly as, that of the view it belongs to.
    #[must_use]
    pub fn explosion(&self, id: Uuid) -> Option<Uuid> {
        let (_, mut view) = self.view(id)?;
        loop {
            match view.shows {
                Shows::Model { explosion, .. } => return explosion,
                Shows::Side { of, .. } | Shows::Section { of, .. } => view = self.view(of)?.1,
            }
        }
    }

    /// The instances the view `id` leaves out of its assembly, those of the view it belongs to.
    #[must_use]
    pub fn left_out(&self, id: Uuid) -> &BTreeSet<Uuid> {
        static NONE: BTreeSet<Uuid> = BTreeSet::new();
        let mut view = self.view(id);
        loop {
            match view.map(|(_, view)| &view.shows) {
                Some(Shows::Model { left_out, .. }) => return left_out,
                Some(Shows::Side { of, .. } | Shows::Section { of, .. }) => view = self.view(*of),
                None => return &NONE,
            }
        }
    }

    /// The first letter, or letters once all are taken, that no section of the drawing has.
    #[must_use]
    #[expect(clippy::missing_panics_doc, reason = "the names never run out")]
    pub fn next_letter(&self) -> String {
        /// Without those that read as numbers, as ISO 128 has it.
        const LETTERS: &[u8] = b"ABCDEFGHJKLMNPRSTUVWXYZ";
        let used: HashSet<&str> = self.letters().collect();
        let name = |mut number: usize| {
            let mut letters = Vec::new();
            loop {
                letters.push(char::from(LETTERS[number % LETTERS.len()]));
                match (number / LETTERS.len()).checked_sub(1) {
                    Some(rest) => number = rest,
                    None => return letters.iter().rev().collect::<String>(),
                }
            }
        };
        let mut names = (0..).map(name);
        let free = names.find(|name| !used.contains(name.as_str()));
        free.expect("a drawing has fewer sections than there are names")
    }

    /// Whether a new section can have `letter`, which none has yet and which is short enough to
    /// stand at a line.
    #[must_use]
    pub fn is_free_letter(&self, letter: &str) -> bool {
        const LONGEST: usize = 8;
        let fits = !letter.trim().is_empty() && letter.chars().count() <= LONGEST;
        fits && !self.letters().any(|other| other == letter)
    }

    fn letters(&self) -> impl Iterator<Item = &str> {
        let views = self.sheets.iter().flat_map(|sheet| &sheet.views);
        views.filter_map(|view| Some(view.section()?.0))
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

    /// Points the views and the numbered parts of data of `map` at their copies.
    pub(crate) fn remap(&mut self, map: &std::collections::HashMap<DataId, DataId>) {
        for sheet in &mut self.sheets {
            let views = sheet.views.iter_mut();
            let shown = views.filter_map(|view| match &mut view.shows {
                Shows::Model { source, .. } => Some(source),
                _ => None,
            });
            let numbers = sheet.parts_tables.iter_mut().flat_map(|t| &mut t.numbers);
            for source in shown.chain(numbers.map(|given| &mut given.part.source)) {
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
        let tables = std::mem::take(&mut sheet.parts_tables);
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
        for table in tables {
            self.add_parts_table(table);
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

    fn add_parts_table(&mut self, table: PartsTable) {
        if self.parts_table(table.id).is_some() || self.parts_table_of(table.view).is_some() {
            return;
        }
        let Some(table) = table.checked() else {
            return;
        };
        let holds = |sheet: &&mut Sheet| {
            let mut views = sheet.views.iter();
            views.any(|view| view.id == table.view && view.parent().is_none())
        };
        if let Some(sheet) = self.sheets.iter_mut().find(holds) {
            sheet.parts_tables.push(table);
        }
    }

    fn add_note(&mut self, sheet: Uuid, note: Note) {
        if self.note(note.id).is_none() {
            if let Some(sheet) = self.sheets.iter_mut().find(|s| s.id == sheet) {
                sheet.notes.push(note);
            }
        }
    }

    fn add_view(&mut self, sheet: Uuid, mut view: View) {
        if self.view(view.id).is_some() {
            return;
        }
        if let Shows::Section {
            letter, cut, at, ..
        } = &mut view.shows
        {
            if !cut.is_valid() || !is_near_paper(*at) {
                return;
            }
            // Two people can take one letter at once, and an undo can bring a taken one back.
            if !self.is_free_letter(letter) {
                *letter = self.next_letter();
            }
        }
        if let Some(sheet) = self.sheets.iter_mut().find(|s| s.id == sheet) {
            // A view only ever belongs to an older one, so they never form a loop.
            let takes = |v: &View| !v.is_iso() && v.section().is_none();
            let has_sides = |of| sheet.views.iter().any(|v| v.id == of && takes(v));
            if view.parent().is_none_or(has_sides) {
                sheet.views.push(view);
            }
        }
    }

    fn edit_view(&mut self, id: Uuid, change: ViewChange) {
        let to_iso = matches!(change, ViewChange::SetDirection(Direction::Iso));
        let mut views = self.sheets.iter().flat_map(|s| &s.views);
        // An Iso view has no sides and sections, so one that has some stays as it is.
        if to_iso && views.any(|v| v.parent() == Some(id)) {
            return;
        }
        let Some(sheet) = (self.sheets.iter_mut()).find(|s| s.views.iter().any(|v| v.id == id))
        else {
            return;
        };
        let Some(view) = sheet.views.iter_mut().find(|v| v.id == id) else {
            return;
        };
        let source = |view: &View| match view.shows {
            Shows::Model { source, .. } => Some(source),
            Shows::Side { .. } | Shows::Section { .. } => None,
        };
        let old = source(view);
        change.apply(view);
        if source(view) != old {
            for table in sheet.parts_tables.iter_mut().filter(|t| t.view == id) {
                table.start_over();
            }
        }
    }

    fn remove_view(&mut self, id: Uuid) {
        let mut gone = vec![id];
        for sheet in &mut self.sheets {
            // Sides and sections come after the view they belong to, so one pass finds them all.
            sheet.views.retain(|view| {
                let goes = view.id == id || view.parent().is_some_and(|of| gone.contains(&of));
                if goes {
                    gone.push(view.id);
                }
                !goes
            });
            (sheet.dimensions).retain(|dimension| !gone.contains(&dimension.view));
            (sheet.parts_tables).retain(|table| !gone.contains(&table.view));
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
            DrawingTransaction::AddPartsTable(table) => self.add_parts_table(*table),
            DrawingTransaction::EditPartsTable { id, change } => {
                let mut tables = self.sheets.iter_mut().flat_map(|s| &mut s.parts_tables);
                if let Some(table) = tables.find(|table| table.id == id) {
                    table.apply(change);
                }
            }
            DrawingTransaction::RemovePartsTable(id) => {
                for sheet in &mut self.sheets {
                    sheet.parts_tables.retain(|table| table.id != id);
                }
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        args.name().into()
    }
}

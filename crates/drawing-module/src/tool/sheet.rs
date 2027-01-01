//! Sheets of paper: a new one at the scale that fits its first view, other paper with what lies
//! on it moved along, the texts of the title block and names.

use super::place::fine;
use super::{written, DrawingTool, Refusal, Writes};
use crate::{
    Drawing, DrawingTransaction, Finite, LengthUnit, NoteChange, Paper, PartsTableChange,
    ProjectionAngle, Scale, Sheet, SheetChange, Shows, TitleBlock, TitleField, View, ViewChange,
};
use uuid::Uuid;

/// The scales drawings are made at, largest first, as paper and model.
pub const SCALES: [(u32, u32); 10] = [
    (10, 1),
    (5, 1),
    (2, 1),
    (1, 1),
    (1, 2),
    (1, 5),
    (1, 10),
    (1, 20),
    (1, 50),
    (1, 100),
];
/// The largest number of a scale.
pub const LARGEST_SCALE: u32 = 1000;
/// The shortest and the longest side of paper in millimeters, the longest one a PDF file can have.
pub const PAPER_SIDES: [f64; 2] = [50.0, 5000.0];
/// How many letters a text of the title block takes, more than its place there shows, and the name
/// of a sheet.
pub const TITLE_LETTERS: usize = 100;
/// The share of the room above the title block that the first view with one beside and one below it
/// fill at most either way.
const FILL: f64 = 0.8;

/// One side of paper of a size of its own.
///
/// # Errors
/// Returns [`Refusal::PaperSide`] outside of [`PAPER_SIDES`].
pub fn paper_side(millimeters: f64) -> Result<Finite, Refusal> {
    let [shortest, longest] = PAPER_SIDES;
    ((shortest..=longest).contains(&millimeters))
        .then(|| fine(millimeters))
        .ok_or(Refusal::PaperSide)
}

/// # Errors
/// Returns [`Refusal::PaperSide`] for a side outside of [`PAPER_SIDES`].
fn check_paper(paper: Paper) -> Result<(), Refusal> {
    if let Paper::Custom { width, height } = paper {
        paper_side(width.get())?;
        paper_side(height.get())?;
    }
    Ok(())
}

/// # Errors
/// Returns [`Refusal::Scale`] over [`LARGEST_SCALE`].
pub(super) fn check_scale(of: Scale) -> Result<(), Refusal> {
    scale(of.paper.get(), of.model.get()).map(|_| ())
}

/// `paper` to `model`.
///
/// # Errors
/// Returns [`Refusal::Scale`] for a zero and over [`LARGEST_SCALE`].
pub fn scale(paper: u32, model: u32) -> Result<Scale, Refusal> {
    Scale::new(paper, model)
        .filter(|_| paper.max(model) <= LARGEST_SCALE)
        .ok_or(Refusal::Scale)
}

/// Center of the space above the title block.
#[must_use]
pub fn middle(sheet: &Sheet) -> [Finite; 2] {
    sheet
        .room()
        .middle()
        .map(|at| Finite::try_from(at).unwrap_or_default())
}

/// The largest scale at which `size` fills no more than [`FILL`] of `room` either way.
fn fitting(size: [f64; 2], room: [f64; 2]) -> Scale {
    let fits = |scale: &Scale| (0..2).all(|axis| size[axis] * scale.factor() <= room[axis] * FILL);
    let mut scales = SCALES
        .into_iter()
        .filter_map(|(paper, model)| Scale::new(paper, model));
    scales
        .clone()
        .find(fits)
        .or_else(|| scales.next_back())
        .unwrap_or(Scale::FULL)
}

/// The paper and scale of a sheet, and settings shared by the whole drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SheetChoice {
    pub paper: Paper,
    pub landscape: bool,
    pub scale: Scale,
    /// Of every sheet of the drawing.
    pub angle: ProjectionAngle,
    /// Of every sheet of the drawing.
    pub length: LengthUnit,
}

impl SheetChoice {
    #[must_use]
    pub const fn of(drawing: &Drawing, sheet: &Sheet) -> Self {
        Self {
            paper: sheet.paper,
            landscape: sheet.landscape,
            scale: sheet.scale,
            angle: drawing.angle(),
            length: drawing.length(),
        }
    }

    /// Width and height of the paper as it lies.
    #[must_use]
    pub fn size(&self) -> [f64; 2] {
        self.sheet().size()
    }

    /// The same on `paper`, lying as it did. A typed size lies as its sides say, so it leaves how
    /// the paper lay alone.
    #[must_use]
    pub fn on(mut self, paper: Paper) -> Self {
        let typed = |paper| matches!(paper, Paper::Custom { .. });
        if typed(self.paper) && !typed(paper) {
            let [width, height] = self.size();
            self.landscape = width > height;
        }
        self.paper = paper;
        self
    }

    /// An empty sheet of that paper.
    fn sheet(&self) -> Sheet {
        let mut sheet = Sheet::new("", self.paper, self.scale);
        sheet.landscape = self.landscape;
        sheet
    }
}

/// The views, notes and parts lists of `sheet` in the same place of the room on the paper of `choice`.
pub fn moved(sheet: &Sheet, choice: &SheetChoice) -> Vec<DrawingTransaction> {
    let (from, to) = (sheet.room(), choice.sheet().room());
    let place = |at: [Finite; 2]| {
        [0, 1].map(|axis| {
            let share = (at[axis].get() - from.low[axis]) / from.size()[axis];
            fine(share.mul_add(to.size()[axis], to.low[axis]))
        })
    };
    let notes = sheet
        .notes()
        .iter()
        .map(|note| DrawingTransaction::EditNote {
            id: note.id,
            change: NoteChange::SetPlace(place(note.at)),
        });
    (sheet.views().iter())
        .filter_map(|view| match view.shows {
            Shows::Model { at, .. } | Shows::Section { at, .. } => {
                Some(DrawingTransaction::EditView {
                    id: view.id,
                    change: ViewChange::SetPlace(place(at)),
                })
            }
            Shows::Side { .. } => None,
        })
        .chain(notes)
        .chain(sheet.parts_tables().iter().filter_map(|table| {
            let at = Some(place(table.at?));
            let change = PartsTableChange::SetPlace(at);
            Some(DrawingTransaction::EditPartsTable {
                id: table.id,
                change,
            })
        }))
        .collect()
}

impl DrawingTool<'_> {
    /// The name of a new sheet: the one `wanted`, or the next number that is free.
    ///
    /// # Errors
    /// Refuses an empty one and one another sheet has.
    pub fn sheet_name(&self, wanted: Option<&str>) -> Result<String, Refusal> {
        let sheets = self.drawing.sheets();
        let used = |name: &str| sheets.iter().any(|sheet| sheet.name.trim() == name);
        if let Some(name) = wanted.map(str::trim) {
            if name.is_empty() {
                return Err(Refusal::NoName);
            }
            return if used(name) {
                Err(Refusal::NameTaken)
            } else {
                Ok(name.to_owned())
            };
        }
        let prefix = texts::untranslated("Sheet");
        let mut number = sheets.len() + 1;
        loop {
            let name = format!("{prefix} {number}");
            if !used(&name) {
                return Ok(name);
            }
            number += 1;
        }
    }

    /// A sheet for a first view of a model of `extent`, its width, height and depth as that view
    /// sees it. Its scale leaves room for a view beside and one below. The first sheet is a level
    /// A4, and any other has the paper and the title block of the last one.
    ///
    /// # Errors
    /// Refuses a model without an extent, an id in use and a name another sheet has.
    pub fn new_sheet(
        &self,
        id: Uuid,
        name: Option<&str>,
        extent: Option<[f64; 3]>,
    ) -> Result<Sheet, Refusal> {
        self.check_unused(id)?;
        let mut sheet = Sheet::new(self.sheet_name(name)?, Paper::A4, Scale::FULL);
        sheet.id = id;
        sheet.landscape = true;
        if let Some(last) = self.drawing.sheets().last() {
            sheet.paper = last.paper;
            sheet.landscape = last.landscape;
            sheet.title = last.title.clone();
        }
        let [width, height, depth] = extent.ok_or(Refusal::NoShape)?;
        sheet.scale = fitting([width + depth, height + depth], sheet.room().size());
        Ok(sheet)
    }

    /// Adds a sheet of [`Self::new_sheet`] with its first view.
    ///
    /// # Errors
    /// Refuses ids in use, a side view or a section, which has nothing to belong to there, and a name, paper or
    /// scale no sheet takes.
    pub fn add_sheet(&self, mut sheet: Sheet, first: View) -> Result<Writes, Refusal> {
        self.check_unused(sheet.id)?;
        self.check_unused(first.id)?;
        if first.id == sheet.id {
            return Err(Refusal::Taken);
        }
        if first.parent().is_some() {
            return Err(Refusal::OtherKind);
        }
        sheet.name = self.sheet_name(Some(&sheet.name))?;
        // A new sheet has the paper of the last one, also of one saved out of bounds.
        let mut sheets = self.drawing.sheets().iter();
        if !sheets.any(|known| known.paper == sheet.paper) {
            check_paper(sheet.paper)?;
        }
        check_scale(sheet.scale)?;
        first.scale.map_or(Ok(()), check_scale)?;
        let id = sheet.id;
        Ok(written([
            DrawingTransaction::AddSheet(sheet),
            DrawingTransaction::AddView {
                sheet: id,
                view: first,
            },
        ]))
    }

    /// Sets what differs between `opened` and `now` on the sheet `id`. On other paper its views
    /// and notes keep their share of the room above the title block. What stays as it was is not
    /// checked, so a sheet saved out of bounds can still be edited.
    ///
    /// # Errors
    /// Refuses a sheet that is gone, paper or a scale out of bounds, and a unit that would
    /// write two different limits as the same number.
    pub fn set_sheet(
        &self,
        id: Uuid,
        opened: &SheetChoice,
        now: &SheetChoice,
    ) -> Result<Writes, Refusal> {
        let old = self.sheet(id)?;
        let sheet = |change| DrawingTransaction::EditSheet { id, change };
        let mut changes = Vec::new();
        let mut target = SheetChoice::of(self.drawing, old);
        if now.paper != opened.paper {
            check_paper(now.paper)?;
            target.paper = now.paper;
            changes.push(sheet(SheetChange::SetPaper(now.paper)));
        }
        if now.landscape != opened.landscape {
            target.landscape = now.landscape;
            changes.push(sheet(SheetChange::SetLandscape(now.landscape)));
        }
        if !changes.is_empty() {
            changes.extend(moved(old, &target));
        }
        if now.scale != opened.scale {
            check_scale(now.scale)?;
            changes.push(sheet(SheetChange::SetScale(now.scale)));
        }
        if now.angle != opened.angle {
            changes.push(DrawingTransaction::SetAngle(now.angle));
        }
        if now.length != opened.length {
            if self.drawing().equal_limits(now.length).is_some() {
                return Err(Refusal::DeviationDigits);
            }
            changes.push(DrawingTransaction::SetLength(now.length));
        }
        Ok(written(changes))
    }

    /// Sets one text of the title block of the sheet `id`.
    ///
    /// # Errors
    /// Refuses a sheet that is gone and more than [`TITLE_LETTERS`].
    pub fn set_title(&self, id: Uuid, field: TitleField, text: String) -> Result<Writes, Refusal> {
        self.sheet(id)?;
        if text.chars().count() > TITLE_LETTERS {
            return Err(Refusal::LongTitle);
        }
        Ok(written([DrawingTransaction::EditSheet {
            id,
            change: SheetChange::SetTitle { field, text },
        }]))
    }

    /// Sets the texts of the title block of the sheet `id` that differ between `opened` and `now`.
    ///
    /// # Errors
    /// As for [`Self::set_title`].
    pub fn set_titles(
        &self,
        id: Uuid,
        opened: &TitleBlock,
        now: &TitleBlock,
    ) -> Result<Writes, Refusal> {
        let mut writes = Writes::new();
        for field in TitleField::ALL {
            if now[field] != opened[field] {
                writes.then(self.set_title(id, field, now[field].clone())?);
            }
        }
        Ok(writes)
    }

    /// # Errors
    /// Refuses a sheet that is gone, an empty name and one another sheet has.
    pub fn rename_sheet(&self, id: Uuid, name: &str) -> Result<Writes, Refusal> {
        let sheet = self.sheet(id)?;
        if sheet.name.trim() == name.trim() {
            return Ok(Writes::new());
        }
        let change = SheetChange::Rename(self.sheet_name(Some(name))?);
        Ok(written([DrawingTransaction::EditSheet { id, change }]))
    }

    /// Puts the sheet `id` at `place`, counted from 0, or last for a greater one.
    ///
    /// # Errors
    /// Returns [`Refusal::Gone`] without that sheet.
    pub fn move_sheet(&self, id: Uuid, place: usize) -> Result<Writes, Refusal> {
        self.sheet(id)?;
        let sheets = self.drawing.sheets();
        let mut others = sheets.iter().map(|sheet| sheet.id).filter(|it| *it != id);
        let stays = sheets.iter().position(|sheet| sheet.id == id) == Some(place);
        let before = others.nth(place);
        let last = before.is_none() && sheets.last().is_some_and(|sheet| sheet.id == id);
        if stays || last {
            return Ok(Writes::new());
        }
        Ok(written([DrawingTransaction::MoveSheet { id, before }]))
    }

    /// Removes the sheet `id` with all that is on it.
    ///
    /// # Errors
    /// Returns [`Refusal::Gone`] without that sheet.
    pub fn remove_sheet(&self, id: Uuid) -> Result<Writes, Refusal> {
        self.sheet(id)?;
        Ok(written([DrawingTransaction::RemoveSheet(id)]))
    }
}

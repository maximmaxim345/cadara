//! Changing a sheet and moving its views and notes with it.

use super::place::fine;
use drawing_module::{
    Drawing, DrawingTransaction, Finite, LengthUnit, NoteChange, Paper, ProjectionAngle, Scale,
    Sheet, SheetChange, Shows, ViewChange,
};
use uuid::Uuid;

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

    /// The field edits and placements needed to go from `opened` to this choice.
    #[must_use]
    pub fn changes(&self, id: Uuid, opened: &Self, drawing: &Drawing) -> Vec<DrawingTransaction> {
        let now = self;
        let sheet = |change| DrawingTransaction::EditSheet { id, change };
        let mut changes = Vec::new();
        if now.paper != opened.paper {
            changes.push(sheet(SheetChange::SetPaper(now.paper)));
        }
        if now.landscape != opened.landscape {
            changes.push(sheet(SheetChange::SetLandscape(now.landscape)));
        }
        if let Some(old) = drawing.sheet(id).filter(|_| !changes.is_empty()) {
            changes.extend(moved(old, now));
        }
        if now.scale != opened.scale {
            changes.push(sheet(SheetChange::SetScale(now.scale)));
        }
        if now.angle != opened.angle {
            changes.push(DrawingTransaction::SetAngle(now.angle));
        }
        if now.length != opened.length {
            changes.push(DrawingTransaction::SetLength(now.length));
        }
        changes
    }
}

/// The views and notes of `sheet` in the same place of the room on the paper of `choice`.
fn moved(sheet: &Sheet, choice: &SheetChoice) -> Vec<DrawingTransaction> {
    let mut other = Sheet::new("", choice.paper, choice.scale);
    other.landscape = choice.landscape;
    let (from, to) = (sheet.room(), other.room());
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
            Shows::Model { at, .. } => Some(DrawingTransaction::EditView {
                id: view.id,
                change: ViewChange::SetPlace(place(at)),
            }),
            Shows::Side { .. } => None,
        })
        .chain(notes)
        .collect()
}

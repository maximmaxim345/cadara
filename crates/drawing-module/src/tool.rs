//! The edits of a drawing without a UI: what the dialogs, the drags and the commands write, and
//! what they refuse.
//!
//! A [`DrawingTool`] reads a drawing and returns the [`Writes`] of one edit, or the [`Refusal`]
//! that says why there is none. The Drawing workspace and the planner of `design-tools` both call
//! it, so an edit has one implementation. It knows no model: how large a model is and how much
//! paper a view takes come in as numbers, and so does what a dimension measures, which
//! `model_io::dimension` works out from the lines of its view.
//!
//! ```
//! use drawing_module::tool::{middle, DrawingTool, Refusal};
//! use drawing_module::{Direction, Drawing, Shows, View};
//! use uuid::Uuid;
//!
//! let source = serde_json::from_value(serde_json::json!(Uuid::from_u128(7))).unwrap();
//! let empty = Drawing::default();
//! let tool = DrawingTool::new(&empty);
//! let sheet = tool.new_sheet(Uuid::from_u128(1), None, Some([80.0, 8.0, 50.0])).unwrap();
//! let front = View::new(Shows::Model {
//!     source,
//!     direction: Direction::Front,
//!     at: middle(&sheet),
//!     explosion: None,
//!     left_out: std::collections::BTreeSet::new(),
//! });
//! let front_id = front.id;
//! let drawing = tool.applied(tool.add_sheet(sheet, front).unwrap());
//! assert_eq!(drawing.sheets()[0].name, "Sheet 1");
//!
//! let tool = DrawingTool::new(&drawing);
//! assert!(tool.remove(front_id).is_ok());
//! assert_eq!(tool.remove(Uuid::from_u128(9)), Err(Refusal::Gone));
//! ```

mod annotate;
mod parts;
pub mod place;
mod sheet;
mod tolerance;
mod view;

pub use annotate::{DimensionEdit, NoteEdit, NOTE_LINES};
pub use parts::PartsTableEdit;
pub(crate) use sheet::moved;
pub use sheet::{
    middle, paper_side, scale, SheetChoice, LARGEST_SCALE, PAPER_SIDES, SCALES, TITLE_LETTERS,
};
pub use tolerance::{fit, own_text, LARGEST_DEVIATION, OWN_LETTERS};
pub use view::{Fit, Moved, ViewEdit, SIDE_GAP};

use crate::{Drawing, DrawingModule, DrawingTransaction, LengthUnit, Sheet};
use module::tool::Write;
use module::DataSection;
use project::{ChangeBuilder, DataView};
use std::convert::Infallible;
use uuid::Uuid;

texts::area!(words, "drawing");

/// What an edit of a drawing writes, all of it to the log, since a drawing has no session data.
pub type Writes = module::tool::Writes<DrawingTransaction, Infallible>;

/// The changes of `writes` in order.
pub fn changes(writes: Writes) -> impl Iterator<Item = DrawingTransaction> {
    writes.into_iter().map(|Write::Persistent(change)| change)
}

/// Records `writes` on `cb`, in order, as changes of `data`.
pub fn record(writes: Writes, data: &DataView<'_, DrawingModule>, cb: &mut ChangeBuilder) {
    for change in changes(writes) {
        data.apply_persistent(change, cb);
    }
}

fn written(changes: impl IntoIterator<Item = DrawingTransaction>) -> Writes {
    let mut writes = Writes::new();
    for change in changes {
        writes.persistent(change);
    }
    writes
}

/// Why a drawing takes no such edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.text())]
pub enum Refusal {
    /// The sheet, view, dimension or note is not in the drawing, or not on that sheet.
    Gone,
    /// The drawing already holds something of that id.
    Taken,
    /// Another sheet has that name.
    NameTaken,
    /// A sheet without a name.
    NoName,
    /// The model has no shape to draw.
    NoShape,
    /// The model of the first view has no shape yet, which gives the first sheet its scale.
    NotBuilt,
    /// A view shows nothing yet.
    NoSource,
    /// What a view showed was deleted.
    SourceGone,
    /// The drawing has no sheet to write on.
    NoSheet,
    /// The sheet has no view to measure in.
    NoView,
    /// The sheet has no view a side view could belong to.
    NoBaseView,
    /// An Iso view has no sides, but another view on the sheet has.
    Iso,
    /// All views on the sheet are Iso, which have no sides.
    OnlyIso,
    /// A view with side views can't turn to Iso.
    HasSides,
    /// A side view has no place, only a view of a model a direction and a model of its own, only a
    /// side view a side, and only a section a line it cuts along.
    OtherKind,
    /// An Iso view or a section, which can't be cut.
    NoCut,
    /// A line of a section without length.
    NoLine,
    /// A section that would cut no part.
    CutsNothing,
    /// A side of the paper outside of [`PAPER_SIDES`].
    PaperSide,
    /// A number of a scale that is zero or over [`LARGEST_SCALE`].
    Scale,
    /// A text of the title block over [`TITLE_LETTERS`].
    LongTitle,
    /// A note without words.
    NoText,
    /// A view that would leave out every part of its assembly.
    NothingLeft,
    /// A view whose parts are listed already.
    HasPartsTable,
    /// A view of a part, or of an assembly without parts, which has nothing to list.
    NoParts,
    /// A size that may be off by nothing or by more than [`LARGEST_DEVIATION`].
    Deviation,
    /// A size that may be off by a number no drawing writes in full.
    DeviationDigits,
    /// Limits that are not a number each, or the upper one not above the lower one.
    Limits,
    /// A text that is no code of a fit.
    Fit,
    /// A fit of a radius or an angle.
    FitKind,
    /// A tolerance beside a text in place of the number.
    ToleranceOfText,
    /// A text in place of the number without words.
    NoOwnText,
    /// An own text over [`OWN_LETTERS`] or over more than one line.
    LongOwnText,
    /// An own text with letters no one sees, which can turn the ones after them around.
    HiddenLetters,
}

impl Refusal {
    /// The words of the tip, the hint or the notice that says so.
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::Gone => texts::untranslated("The drawing no longer holds this."),
            Self::Taken => texts::untranslated("The drawing already holds something of this id."),
            Self::NameTaken => words::drawing_sheet_name_taken(),
            Self::NoName => words::drawing_sheet_no_name(),
            Self::NoShape => words::drawing_no_shape(),
            Self::NotBuilt => words::drawing_not_built(),
            Self::NoSource => words::drawing_no_source(),
            Self::SourceGone => words::drawing_source_gone(),
            Self::NoSheet => words::drawing_no_sheet(),
            Self::NoView => words::drawing_no_view(),
            Self::NoBaseView => words::drawing_no_base_view(),
            Self::Iso => words::drawing_iso_selected(),
            Self::OnlyIso => words::drawing_only_iso(),
            Self::HasSides => words::drawing_has_sides(),
            Self::OtherKind => texts::untranslated("This kind of view has no such field."),
            Self::NoCut => words::drawing_no_cut(),
            Self::NoLine => words::drawing_no_line(),
            Self::CutsNothing => words::drawing_cuts_nothing(),
            Self::PaperSide => words::drawing_paper_side(),
            Self::Scale => words::drawing_scale(),
            Self::LongTitle => {
                texts::untranslated("A text of the title block takes up to 100 letters.")
            }
            Self::NoText => words::drawing_note_empty(),
            Self::NothingLeft => words::drawing_nothing_left(),
            Self::HasPartsTable => words::drawing_has_parts_list(),
            Self::NoParts => words::drawing_no_parts(),
            Self::Deviation => words::drawing_deviation(),
            Self::DeviationDigits => words::drawing_deviation_digits(),
            Self::Limits => words::drawing_limits_order(),
            Self::Fit => words::drawing_no_fit(),
            Self::FitKind => words::drawing_fit_kind(),
            Self::ToleranceOfText => {
                texts::untranslated("A text in place of the number takes no tolerance.")
            }
            Self::NoOwnText => words::drawing_no_own_text(),
            Self::LongOwnText => texts::untranslated(
                "The own text of a dimension takes up to 100 letters in a line.",
            ),
            Self::HiddenLetters => words::drawing_hidden_letters(),
        }
    }
}

/// The edits of one drawing.
#[derive(Debug, Clone, Copy)]
pub struct DrawingTool<'a> {
    drawing: &'a Drawing,
    tolerance_unit: LengthUnit,
    unfinished: bool,
}

impl<'a> DrawingTool<'a> {
    /// Whether it writes only the preview of an open dialog.
    #[must_use]
    pub const fn is_preview(&self) -> bool {
        self.unfinished
    }

    #[must_use]
    pub const fn new(drawing: &'a Drawing) -> Self {
        Self {
            drawing,
            tolerance_unit: drawing.length(),
            unfinished: false,
        }
    }

    /// For the preview of an open dialog, which also shows a note while its text is empty.
    #[must_use]
    pub const fn previewing(drawing: &'a Drawing) -> Self {
        Self {
            unfinished: true,
            ..Self::new(drawing)
        }
    }

    /// Checks the precision of a tolerance in the unit it was typed in, even if the drawing
    /// changed units while the dialog was open.
    #[must_use]
    pub const fn reading_tolerance_in(mut self, unit: LengthUnit) -> Self {
        self.tolerance_unit = unit;
        self
    }

    #[must_use]
    pub const fn drawing(&self) -> &'a Drawing {
        self.drawing
    }

    /// The drawing once `writes` are in it.
    #[must_use]
    pub fn applied(&self, writes: Writes) -> Drawing {
        let mut drawing = self.drawing.clone();
        for change in changes(writes) {
            drawing.apply(change);
        }
        drawing
    }

    /// Removes the dimension, the note, the parts list, the view or the sheet `id`.
    ///
    /// # Errors
    /// Returns [`Refusal::Gone`] when the drawing holds none.
    pub fn remove(&self, id: Uuid) -> Result<Writes, Refusal> {
        self.remove_dimension(id)
            .or_else(|_| self.remove_note(id))
            .or_else(|_| self.remove_parts_table(id))
            .or_else(|_| self.remove_view(id))
            .or_else(|_| self.remove_sheet(id))
    }

    /// Whether `id` is free for something new. A drawing ignores a second one of an id.
    ///
    /// # Errors
    /// Returns [`Refusal::Taken`] when a sheet, view, dimension, note or parts list has it.
    pub fn check_unused(&self, id: Uuid) -> Result<(), Refusal> {
        let drawing = self.drawing;
        let taken = drawing.sheet(id).is_some()
            || drawing.view(id).is_some()
            || drawing.dimension(id).is_some()
            || drawing.note(id).is_some()
            || drawing.parts_table(id).is_some();
        if taken {
            Err(Refusal::Taken)
        } else {
            Ok(())
        }
    }

    fn sheet(&self, id: Uuid) -> Result<&'a Sheet, Refusal> {
        self.drawing.sheet(id).ok_or(Refusal::Gone)
    }
}

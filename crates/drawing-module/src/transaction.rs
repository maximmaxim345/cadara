//! The changes of a drawing. Each sets one field, so two people editing different fields of one
//! view both keep what they set.

use crate::number::is_near_paper;
use crate::{
    Cut, Dimension, DimensionText, Direction, Finite, GivenTolerance, LengthUnit, Measures, Note,
    Paper, PartNumber, PartsTable, ProjectionAngle, Scale, Sheet, Shows, Side, TitleField, View,
};
use project::DataId;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A change of a drawing. One to a sheet, view, dimension, note or parts list that is gone does
/// nothing.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DrawingTransaction {
    SetAngle(ProjectionAngle),
    SetLength(LengthUnit),
    /// Adds a sheet with its views, dimensions and notes, each as if added after it. Does nothing
    /// when a sheet has its id or its paper has no size.
    AddSheet(Sheet),
    EditSheet {
        id: Uuid,
        change: SheetChange,
    },
    /// Removes the sheet and what is on it.
    RemoveSheet(Uuid),
    /// Puts the sheet right before another one, or last without one. Does nothing when either is
    /// gone.
    MoveSheet {
        id: Uuid,
        before: Option<Uuid>,
    },
    /// Does nothing when a view of the drawing has its id, or when it is a side or a section of an
    /// Iso view, of a section or of a view the sheet does not hold. A section whose line has no
    /// length or lies far from any model, or that lies far off the paper, is not added either, and
    /// one whose letter is taken gets the next free one.
    AddView {
        sheet: Uuid,
        view: View,
    },
    EditView {
        id: Uuid,
        change: ViewChange,
    },
    /// Removes the view, its sides and sections and theirs, with their dimensions.
    RemoveView(Uuid),
    /// Adds a dimension to the sheet of its view. Does nothing without that view or when a
    /// dimension of the drawing has its id.
    AddDimension(Box<Dimension>),
    EditDimension {
        id: Uuid,
        change: DimensionChange,
    },
    RemoveDimension(Uuid),
    /// Does nothing when a note of the drawing has its id.
    AddNote {
        sheet: Uuid,
        note: Note,
    },
    EditNote {
        id: Uuid,
        change: NoteChange,
    },
    RemoveNote(Uuid),
    /// Adds a parts list to the sheet of its view. Does nothing without that view, when it shows no
    /// model of its own or has a list, or when a list of the drawing has its id.
    AddPartsTable(Box<PartsTable>),
    EditPartsTable {
        id: Uuid,
        change: PartsTableChange,
    },
    RemovePartsTable(Uuid),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SheetChange {
    Rename(String),
    /// Does nothing when the paper has no size.
    SetPaper(Paper),
    SetLandscape(bool),
    SetScale(Scale),
    SetTitle {
        field: TitleField,
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ViewChange {
    /// Does nothing to a side view and a section, like the next one. Another source ends the exploded view and
    /// brings back what was left out, which belong to the old one, and a parts list starts to count
    /// anew.
    SetSource(DataId),
    /// [`Direction::Iso`] does nothing to a view that has sides or sections either.
    SetDirection(Direction),
    /// Does nothing to a side view, and none far off the paper to a section.
    SetPlace([Finite; 2]),
    /// Does nothing to any but a side view, like the next one.
    SetSide(Side),
    SetGap(Finite),
    SetScale(Option<Scale>),
    SetHidden(bool),
    SetSmooth(bool),
    SetCenters(bool),
    SetAxes(bool),
    /// Does nothing to a side view and a section, which show that of the view they belong to.
    SetExplosion(Option<Uuid>),
    /// Leaves an instance out or shows it again, one at a time, so that two people can each leave
    /// out their own. Does nothing to a side view and a section either.
    SetPartShown {
        part: Uuid,
        shown: bool,
    },
    /// [`crate::Cut::line`]. Does nothing to any but a section, like the next two, and none without
    /// a length or far from any model does something.
    SetCutLine([[Finite; 2]; 2]),
    SetFlipped(bool),
    /// Whether a section keeps an instance whole, one at a time as well.
    SetPartWhole {
        part: Uuid,
        whole: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DimensionChange {
    SetMeasures(Box<Measures>),
    SetPlace([Finite; 2]),
    SetDecimals(Option<u8>),
    SetTolerance(Option<GivenTolerance>),
    SetText(Option<DimensionText>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NoteChange {
    SetText(String),
    SetPlace([Finite; 2]),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PartsTableChange {
    /// `None` puts it on the title block. A place far off the paper does nothing, as for
    /// [`Self::PlaceBalloon`].
    SetPlace(Option<[Finite; 2]>),
    /// Gives parts their numbers. One that has a number keeps it, a number another part has goes to
    /// the next free one, and a number of the same part with other parameters goes to the new ones.
    GiveNumbers(Vec<PartNumber>),
    SetBalloons(bool),
    /// Puts the circle of a number from the middle of the view, `None` lets it find a place.
    PlaceBalloon {
        number: u32,
        at: Option<[Finite; 2]>,
    },
}

impl DrawingTransaction {
    /// The one of the `changes` of an edit that names it: its first view, which brings the first
    /// sheet along, else the first change.
    pub fn naming<'a>(changes: impl IntoIterator<Item = &'a Self>) -> Option<&'a Self> {
        let mut changes = changes.into_iter();
        let first = changes.next()?;
        let is_view = |change: &&Self| matches!(change, Self::AddView { .. });
        std::iter::once(first)
            .chain(changes)
            .find(is_view)
            .or(Some(first))
    }

    pub(crate) const fn name(&self) -> &'static str {
        match self {
            Self::SetAngle(_) => "Set projection angle",
            Self::SetLength(_) => "Set length unit",
            Self::AddSheet(_) => "Add sheet",
            Self::EditSheet { change, .. } => match change {
                SheetChange::Rename(_) => "Rename sheet",
                SheetChange::SetPaper(_) | SheetChange::SetLandscape(_) => "Set paper",
                SheetChange::SetScale(_) => "Set sheet scale",
                SheetChange::SetTitle { .. } => "Edit title block",
            },
            Self::RemoveSheet(_) => "Delete sheet",
            Self::MoveSheet { .. } => "Move sheet",
            Self::AddView { .. } => "Add view",
            Self::EditView { change, .. } => match change {
                ViewChange::SetPlace(_) | ViewChange::SetGap(_) => "Move view",
                _ => "Edit view",
            },
            Self::RemoveView(_) => "Delete view",
            Self::AddDimension(_) => "Add dimension",
            Self::EditDimension { change, .. } => match change {
                DimensionChange::SetPlace(_) => "Move dimension",
                _ => "Edit dimension",
            },
            Self::RemoveDimension(_) => "Delete dimension",
            Self::AddNote { .. } => "Add note",
            Self::EditNote { change, .. } => match change {
                NoteChange::SetPlace(_) => "Move note",
                NoteChange::SetText(_) => "Edit note",
            },
            Self::RemoveNote(_) => "Delete note",
            Self::AddPartsTable(_) => "Add parts list",
            Self::EditPartsTable { change, .. } => match change {
                PartsTableChange::SetPlace(_) => "Move parts list",
                PartsTableChange::PlaceBalloon { .. } => "Move balloon",
                _ => "Edit parts list",
            },
            Self::RemovePartsTable(_) => "Delete parts list",
        }
    }
}

impl SheetChange {
    pub(crate) fn apply(self, sheet: &mut Sheet) {
        match self {
            Self::Rename(name) => sheet.name = name,
            Self::SetPaper(paper) if paper.is_valid() => sheet.paper = paper,
            Self::SetPaper(_) => {}
            Self::SetLandscape(landscape) => sheet.landscape = landscape,
            Self::SetScale(scale) => sheet.scale = scale,
            Self::SetTitle { field, text } => sheet.title[field] = text,
        }
    }
}

impl ViewChange {
    pub(crate) fn apply(self, view: &mut View) {
        match (self, &mut view.shows) {
            (
                Self::SetSource(new),
                Shows::Model {
                    source,
                    explosion,
                    left_out,
                    ..
                },
            ) => {
                if *source != new {
                    *explosion = None;
                    left_out.clear();
                }
                *source = new;
            }
            (Self::SetExplosion(new), Shows::Model { explosion, .. }) => *explosion = new,
            (Self::SetPartShown { part, shown }, Shows::Model { left_out, .. }) => {
                if shown {
                    left_out.remove(&part);
                } else {
                    left_out.insert(part);
                }
            }
            (Self::SetDirection(new), Shows::Model { direction, .. }) => *direction = new,
            (Self::SetPlace(new), Shows::Section { at, .. }) => {
                if is_near_paper(new) {
                    *at = new;
                }
            }
            (Self::SetPlace(new), Shows::Model { at, .. }) => *at = new,
            (Self::SetCutLine(line), Shows::Section { cut, .. }) => {
                if Cut::along(line).is_valid() {
                    cut.line = line;
                }
            }
            (Self::SetFlipped(flipped), Shows::Section { cut, .. }) => cut.flipped = flipped,
            (Self::SetPartWhole { part, whole }, Shows::Section { cut, .. }) => {
                if whole {
                    cut.whole.insert(part);
                } else {
                    cut.whole.remove(&part);
                }
            }
            (Self::SetSide(new), Shows::Side { side, .. }) => *side = new,
            (Self::SetGap(new), Shows::Side { gap, .. }) => *gap = new,
            (Self::SetScale(scale), _) => view.scale = scale,
            (Self::SetHidden(hidden), _) => view.hidden = hidden,
            (Self::SetSmooth(smooth), _) => view.smooth = smooth,
            (Self::SetCenters(centers), _) => view.centers = centers,
            (Self::SetAxes(axes), _) => view.axes = axes,
            (
                Self::SetSource(_)
                | Self::SetDirection(_)
                | Self::SetExplosion(_)
                | Self::SetPartShown { .. },
                Shows::Side { .. } | Shows::Section { .. },
            )
            | (Self::SetPlace(_), Shows::Side { .. })
            | (Self::SetSide(_) | Self::SetGap(_), Shows::Model { .. } | Shows::Section { .. })
            | (
                Self::SetCutLine(_) | Self::SetFlipped(_) | Self::SetPartWhole { .. },
                Shows::Model { .. } | Shows::Side { .. },
            ) => {}
        }
    }
}

impl DimensionChange {
    pub(crate) fn apply(self, dimension: &mut Dimension) {
        match self {
            Self::SetMeasures(measures) => dimension.measures = *measures,
            Self::SetPlace(at) => dimension.at = at,
            Self::SetDecimals(decimals) => dimension.decimals = decimals,
            Self::SetTolerance(tolerance) => dimension.tolerance = tolerance,
            Self::SetText(text) => dimension.text = text,
        }
    }
}

impl NoteChange {
    pub(crate) fn apply(self, note: &mut Note) {
        match self {
            Self::SetText(text) => note.text = text,
            Self::SetPlace(at) => note.at = at,
        }
    }
}

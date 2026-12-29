//! The Sheet dialog: the paper and the scale of a sheet, and on which side of a view its side
//! views lie.

use crate::boundary::DialogMessage;
use crate::dialog::{drop_list, scale_field, segments, Dialog, Dropped, List, Steps};
use crate::panels::{note, paper_name};
use crate::place::fine;
use crate::{Cx, DrawingWorkspace, Message, ViewCx};
use drawing_module::{
    Drawing, DrawingTransaction, Finite, LengthUnit, NoteChange, Paper, ProjectionAngle, Scale,
    Sheet, SheetChange, Shows, ViewChange,
};
use iced::widget::column;
use iced::Element;
use uuid::Uuid;
use workspace_kit::ui::numbers::format_value;

pub const PAPERS: [Paper; 10] = [
    Paper::A4,
    Paper::A3,
    Paper::A2,
    Paper::A1,
    Paper::A0,
    Paper::AnsiA,
    Paper::AnsiB,
    Paper::AnsiC,
    Paper::AnsiD,
    Paper::AnsiE,
];
/// The shortest and the longest side of paper in millimeters, the longest one a PDF file can have.
const SIDES: [f64; 2] = [50.0, 5000.0];
const REFUSED: &str = "A length from 50 to 5000 mm.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub paper: Paper,
    pub landscape: bool,
    pub scale: Scale,
    /// Of every sheet of the drawing.
    pub angle: ProjectionAngle,
    /// Of every sheet of the drawing.
    pub length: LengthUnit,
}

#[derive(Debug)]
pub struct SheetDialog {
    pub id: Uuid,
    pub choices: Steps<Choice>,
    pub dropped: Dropped,
    /// The side of the paper being typed, its width or its height.
    pub side: Option<(usize, String)>,
}

/// Messages of the Sheet dialog.
#[derive(Debug, Clone)]
pub enum SheetMessage {
    Paper(Paper),
    /// Paper of its own size.
    Custom,
    Landscape(bool),
    /// A key typed into the width or the height.
    TypeSide(usize, String),
    Angle(ProjectionAngle),
    Length(LengthUnit),
}

/// The side of paper a person typed, in hundredths of a millimeter at the finest.
fn read_side(typed: &str) -> Option<Finite> {
    let side = typed.trim().replace(',', ".").parse::<f64>().ok()?;
    (SIDES[0]..=SIDES[1]).contains(&side).then(|| fine(side))
}

impl SheetDialog {
    pub fn update(&mut self, message: SheetMessage) {
        let mut choice = self.choices.now;
        match message {
            SheetMessage::Paper(paper) => return self.pick_paper(paper),
            SheetMessage::Custom => return self.pick_custom(),
            SheetMessage::TypeSide(axis, typed) => return self.type_side(axis, typed),
            SheetMessage::Landscape(landscape) => choice.landscape = landscape,
            SheetMessage::Angle(angle) => choice.angle = angle,
            SheetMessage::Length(length) => choice.length = length,
        }
        self.choices.set(choice);
    }

    /// Puts the sheet on `paper`, lying as it did.
    fn pick_paper(&mut self, paper: Paper) {
        self.side = None;
        let mut choice = self.choices.now;
        let [width, height] = paper_size(&choice);
        if matches!(choice.paper, Paper::Custom { .. }) {
            choice.landscape = width.get() > height.get();
        }
        choice.paper = paper;
        self.choices.set(choice);
    }

    /// Paper of its own size, starting from the size it has.
    fn pick_custom(&mut self) {
        let [width, height] = paper_size(&self.choices.now);
        self.pick_paper(Paper::Custom { width, height });
    }

    fn type_side(&mut self, axis: usize, typed: String) {
        if self.side.as_ref().is_some_and(|(other, _)| *other != axis) {
            self.choices.end_typing();
        }
        let mut sides = paper_size(&self.choices.now);
        let choice = read_side(&typed).map(|side| {
            sides[axis] = side;
            let [width, height] = sides;
            Choice {
                paper: Paper::Custom { width, height },
                ..self.choices.now
            }
        });
        self.choices.type_in(choice);
        self.side = Some((axis, typed));
    }

    pub fn refuses_side(&self) -> bool {
        (self.side.as_ref()).is_some_and(|(_, typed)| read_side(typed).is_none())
    }

    /// What Accept writes. On other paper the views keep their share of the room above the title
    /// block.
    pub fn changes(&self, drawing: &Drawing) -> Vec<DrawingTransaction> {
        self.choices
            .now
            .changes(self.id, &self.choices.opened, drawing)
    }
}

impl Choice {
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

/// Width and height of the paper as it lies.
fn paper_size(choice: &Choice) -> [Finite; 2] {
    let mut sheet = Sheet::new("", choice.paper, choice.scale);
    sheet.landscape = choice.landscape;
    sheet.size().map(fine)
}

/// The views and notes of `sheet` in the same place of the room on the paper of `choice`.
fn moved(sheet: &Sheet, choice: &Choice) -> Vec<DrawingTransaction> {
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

impl DrawingWorkspace {
    /// Opens the dialog of the sheet `id` and shows the sheet.
    pub(crate) fn edit_sheet(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        if self.busy() {
            return;
        }
        let drawing = Self::drawing(cx.view, self.data);
        let Some(sheet) = drawing.sheet(id) else {
            return;
        };
        let choice = Choice::of(drawing, sheet);
        self.show_sheet(cx, id);
        self.dialog = Some(Dialog::Sheet(SheetDialog {
            id,
            choices: Steps::new(choice),
            dropped: Dropped::default(),
            side: None,
        }));
        cx.request(workspace::Request::ShowView);
    }

    pub(crate) fn sheet_body<'a>(
        &self,
        cx: &ViewCx<'a>,
        dialog: &'a SheetDialog,
    ) -> Element<'a, Message> {
        let Choice {
            scale,
            angle,
            length,
            ..
        } = dialog.choices.now;
        let angles = [
            ("First angle", ProjectionAngle::First),
            ("Third angle", ProjectionAngle::Third),
        ];
        let units = [
            ("mm", LengthUnit::Millimeters),
            ("inch", LengthUnit::Inches),
        ];
        let means = match angle {
            ProjectionAngle::First => "The view from the right lies on the left.",
            ProjectionAngle::Third => "The view from the right lies on the right.",
        };
        let several = Self::drawing(cx.view, self.data).sheets().len() > 1;
        column![
            paper_rows(dialog),
            scale_field(
                Some(scale),
                None,
                dialog.dropped.list,
                &dialog.dropped.typed
            ),
            segments("Side views", angle, angles, |angle| Some(
                DialogMessage::Sheet(SheetMessage::Angle(angle))
            )),
            note(means),
            segments("Lengths in", length, units, |length| Some(
                DialogMessage::Sheet(SheetMessage::Length(length))
            )),
        ]
        .push(several.then(|| note("The side views and the unit are the same on every sheet.")))
        .spacing(8)
        .into()
    }
}

/// The Paper row, and how the paper lies or how large it is.
fn paper_rows(dialog: &SheetDialog) -> Element<'_, Message> {
    let Choice {
        paper, landscape, ..
    } = dialog.choices.now;
    let named = !matches!(paper, Paper::Custom { .. });
    let row = |name: String, chosen, message| {
        icara::tree_row(icara::RowIcon::Icon(icara::Icon::Drawing), name)
            .selected(chosen)
            .on_press(Message::Dialog(DialogMessage::Sheet(message)))
            .into()
    };
    let rows = || {
        (PAPERS.into_iter())
            .map(|other| {
                let chosen = paper == other;
                row(sized_name(other), chosen, SheetMessage::Paper(other))
            })
            .chain([row("Custom".into(), !named, SheetMessage::Custom)])
            .collect()
    };
    let shown = if named {
        paper_name(paper)
    } else {
        "Custom".into()
    };
    let field = icara::selection_field("Paper", Some(shown), "");
    let rows = column![drop_list(
        field,
        List::Papers,
        dialog.dropped.list,
        rows,
        None
    )]
    .spacing(8);
    if named {
        let ways = [("Landscape", true), ("Portrait", false)];
        return rows
            .push(segments("Orientation", landscape, ways, |way| {
                Some(DialogMessage::Sheet(SheetMessage::Landscape(way)))
            }))
            .into();
    }
    let sides = paper_size(&dialog.choices.now);
    let side = |axis: usize, name| {
        let typed = (dialog.side.as_ref()).filter(|(typed, _)| *typed == axis);
        let refused = typed.is_some_and(|(_, typed)| read_side(typed).is_none());
        let shown = typed.map_or_else(
            || format_value(sides[axis].get()),
            |(_, typed)| typed.clone(),
        );
        icara::value_field(name, shown, "mm")
            .on_input(move |typed| {
                Message::Dialog(DialogMessage::Sheet(SheetMessage::TypeSide(axis, typed)))
            })
            .on_submit(Message::Confirm)
            .error(refused.then_some(REFUSED))
    };
    rows.push(side(0, "Width")).push(side(1, "Height")).into()
}

/// The name of a paper with its size.
fn sized_name(paper: Paper) -> String {
    let [width, height] = paper.size().map(format_value);
    format!("{} ({width} x {height} mm)", paper_name(paper))
}

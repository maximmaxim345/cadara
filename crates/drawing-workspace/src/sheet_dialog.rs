//! The Sheet dialog: the paper and the scale of a sheet, and on which side of a view its side
//! views lie.

use crate::boundary::DialogMessage;
use crate::dialog::{drop_list, scale_field, segments, Dialog, Dropped, List, Steps};
use crate::dimension_text::with_unit;
use crate::panels::{note, paper_name};
use crate::place::fine;
use crate::{says, Cx, DrawingWorkspace, Message, ViewCx};
use drawing_module::tool::{paper_side, DrawingTool, Refusal, SheetChoice, Writes, TITLE_LETTERS};
use drawing_module::{Finite, LengthUnit, Paper, ProjectionAngle};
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

/// The inputs of the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub name: String,
    pub paper: SheetChoice,
}

#[derive(Debug)]
pub struct SheetDialog {
    pub id: Uuid,
    pub choices: Steps<Choice>,
    pub dropped: Dropped,
    typed: Option<Typed>,
}

/// The field typed into last, whose typing is one step.
#[derive(Debug, PartialEq)]
enum Typed {
    Name,
    /// The width or the height of the paper, as typed.
    Side(usize, String),
}

impl Typed {
    /// Whether both are of one field.
    fn same_field(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Side(axis, _), Self::Side(other, _)) => axis == other,
            (Self::Name, Self::Name) => true,
            _ => false,
        }
    }
}

/// Messages of the Sheet dialog.
#[derive(Debug, Clone)]
pub enum SheetMessage {
    /// A key typed into the name.
    Name(String),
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
    paper_side(side).ok()
}

impl SheetDialog {
    pub fn update(&mut self, message: SheetMessage) {
        let mut choice = self.choices.now.clone();
        match message {
            SheetMessage::Name(name) => return self.type_name(&name),
            SheetMessage::TypeSide(axis, typed) => return self.type_side(axis, typed),
            SheetMessage::Paper(paper) => {
                self.typed = None;
                choice.paper = choice.paper.on(paper);
            }
            // Paper of its own size, starting from the size it has.
            SheetMessage::Custom => {
                self.typed = None;
                let [width, height] = paper_size(&choice.paper);
                choice.paper = choice.paper.on(Paper::Custom { width, height });
            }
            SheetMessage::Landscape(landscape) => choice.paper.landscape = landscape,
            SheetMessage::Angle(angle) => choice.paper.angle = angle,
            SheetMessage::Length(length) => choice.paper.length = length,
        }
        self.choices.set(choice);
    }

    /// Notes what is typed into, which starts a step of its own in another field.
    fn typing(&mut self, typed: Typed) {
        if (self.typed.as_ref()).is_some_and(|before| !before.same_field(&typed)) {
            self.choices.end_typing();
        }
        self.typed = Some(typed);
    }

    /// Takes the new `name`, cut to its longest.
    fn type_name(&mut self, name: &str) {
        self.typing(Typed::Name);
        let mut choice = self.choices.now.clone();
        choice.name = name.chars().take(TITLE_LETTERS).collect();
        self.choices.type_in(Some(choice));
    }

    fn type_side(&mut self, axis: usize, typed: String) {
        let side = read_side(&typed);
        self.typing(Typed::Side(axis, typed));
        let mut choice = self.choices.now.clone();
        self.choices.type_in(side.map(|side| {
            let mut sides = paper_size(&choice.paper);
            sides[axis] = side;
            let [width, height] = sides;
            choice.paper.paper = Paper::Custom { width, height };
            choice
        }));
    }

    /// The side of the paper being typed, its width or its height.
    fn side(&self) -> Option<(usize, &str)> {
        match &self.typed {
            Some(Typed::Side(axis, typed)) => Some((*axis, typed)),
            _ => None,
        }
    }

    pub fn refuses_side(&self) -> bool {
        (self.side()).is_some_and(|(_, typed)| read_side(typed).is_none())
    }

    pub fn step(&mut self, redo: bool) -> bool {
        self.typed = None;
        self.choices.step(redo)
    }

    /// The new name, empty while it is the one it has.
    pub fn typed_name(&self) -> String {
        let Steps { now, opened, .. } = &self.choices;
        if now.name == opened.name {
            String::new()
        } else {
            now.name.clone()
        }
    }

    /// What Accept writes with `tool`.
    pub fn changes(&self, tool: DrawingTool<'_>) -> Result<Writes, Refusal> {
        let Steps { now, opened, .. } = &self.choices;
        let mut writes = tool.set_sheet(self.id, &opened.paper, &now.paper)?;
        if now.name != opened.name {
            // Another name can't be written yet, which leaves the rest of the preview alone.
            writes.then(tool.rename_sheet(self.id, &now.name).unwrap_or_default());
        }
        Ok(writes)
    }
}

/// Width and height of the paper as it lies.
fn paper_size(choice: &SheetChoice) -> [Finite; 2] {
    choice.size().map(fine)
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
        let choice = Choice {
            name: sheet.name.clone(),
            paper: SheetChoice::of(drawing, sheet),
        };
        self.show_sheet(cx, id);
        self.dialog = Some(Dialog::Sheet(SheetDialog {
            id,
            choices: Steps::new(choice),
            dropped: Dropped::default(),
            typed: None,
        }));
        cx.request(workspace::Request::ShowView);
    }

    /// Why the sheet of the open dialog can't have the name typed for it.
    pub(crate) fn name_refused(&self, cx: &ViewCx<'_>) -> Option<Refusal> {
        let Some(Dialog::Sheet(dialog)) = &self.dialog else {
            return None;
        };
        let Steps { now, opened, .. } = &dialog.choices;
        let renamed = now.name != opened.name;
        renamed
            .then(|| self.tool(cx).rename_sheet(dialog.id, &now.name).err())
            .flatten()
    }

    /// Which dimension would lose the difference between its limits.
    pub(crate) fn unit_refused(&self, cx: &ViewCx<'_>) -> Option<String> {
        let Some(Dialog::Sheet(dialog)) = &self.dialog else {
            return None;
        };
        let Steps { now, opened, .. } = &dialog.choices;
        if now.paper.length == opened.paper.length {
            return None;
        }
        let drawing = Self::drawing(cx.view, self.data);
        let (sheet, at) = drawing.equal_limits(now.paper.length)?;
        let words = self.dimensions.words(sheet.dimensions()[at].id);
        let label = words.map_or_else(
            || (at + 1).to_string(),
            |words| with_unit(words, drawing.length()),
        );
        Some(says::drawing_equal_limits(label, &sheet.name))
    }

    pub(crate) fn sheet_body<'a>(
        &self,
        cx: &ViewCx<'a>,
        dialog: &'a SheetDialog,
    ) -> Element<'a, Message> {
        let SheetChoice {
            scale,
            angle,
            length,
            ..
        } = dialog.choices.now.paper;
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
        // The name of the only sheet shows nowhere but in the panel.
        let name = several.then(|| {
            icara::text_field(
                says::drawing_sheet_name(),
                &dialog.choices.now.name,
                "",
                |name| Message::Dialog(DialogMessage::Sheet(SheetMessage::Name(name))),
            )
            .on_submit(Message::Confirm)
        });
        column![
            name,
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
    let SheetChoice {
        paper, landscape, ..
    } = dialog.choices.now.paper;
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
    let sides = paper_size(&dialog.choices.now.paper);
    let side = |axis: usize, name| {
        let typed = (dialog.side()).filter(|(typed, _)| *typed == axis);
        let refused = typed.is_some_and(|(_, typed)| read_side(typed).is_none());
        let shown = typed.map_or_else(
            || format_value(sides[axis].get()),
            |(_, typed)| typed.to_owned(),
        );
        icara::value_field(name, shown, "mm")
            .on_input(move |typed| {
                Message::Dialog(DialogMessage::Sheet(SheetMessage::TypeSide(axis, typed)))
            })
            .on_submit(Message::Confirm)
            .error(refused.then(|| Refusal::PaperSide.text()))
    };
    rows.push(side(0, "Width")).push(side(1, "Height")).into()
}

/// The name of a paper with its size.
fn sized_name(paper: Paper) -> String {
    let [width, height] = paper.size().map(format_value);
    format!("{} ({width} x {height} mm)", paper_name(paper))
}

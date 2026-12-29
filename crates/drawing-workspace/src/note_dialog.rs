//! The Note dialog: the lines of a note, which a click or a drag on the sheet places.

use crate::boundary::DialogMessage;
use crate::dialog::{lines, Dialog, Steps};
use crate::place::fine;
use crate::sheet_view::Place;
use crate::title_dialog::missing_letters;
use crate::{Cx, DrawingWorkspace, Message};
use drawing_module::{DrawingTransaction, Finite, Note, NoteChange, Sheet};
use iced::widget::{column, Column};
use iced::Element;
use uuid::Uuid;
use workspace::Read;

/// Millimeters of paper from the border to a new note, and between it and the one above.
const INSET: f64 = 10.0;
/// The field the keyboard writes into when the dialog opens.
const FIRST: iced::widget::Id = iced::widget::Id::new("drawing-note");
/// The names of the fields, one for each line a note can have.
const LINES: [&str; 8] = [
    "Text", "Line 2", "Line 3", "Line 4", "Line 5", "Line 6", "Line 7", "Line 8",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub text: String,
    pub at: [Finite; 2],
}

#[derive(Debug)]
pub struct NoteDialog {
    pub id: Uuid,
    sheet: Uuid,
    /// The note is not on the sheet yet.
    pub new: bool,
    pub choices: Steps<Choice>,
    /// The line typed into last, whose typing is one step.
    typing: Option<usize>,
    /// The keyboard goes to the first line next.
    focus: bool,
}

impl NoteDialog {
    pub fn type_in(&mut self, line: usize, typed: &str) {
        if self.typing.replace(line) != Some(line) {
            self.choices.end_typing();
        }
        let now = self.choices.now.clone();
        let mut written: Vec<_> = now.text.split('\n').map(str::to_owned).collect();
        written.resize(written.len().max(line + 1), String::new());
        written[line] = typed.replace(char::is_control, " ");
        while written.pop_if(|line| line.is_empty()).is_some() {}
        let text = written.join("\n");
        self.choices.type_in(Some(Choice { text, ..now }));
    }

    pub fn step(&mut self, redo: bool) -> bool {
        self.typing = None;
        self.choices.step(redo)
    }

    pub fn place(&mut self, at: Place) {
        self.typing = None;
        let now = self.choices.now.clone();
        self.choices.set(Choice {
            at: at.map(fine),
            ..now
        });
    }

    pub fn is_empty(&self) -> bool {
        self.choices.now.text.trim().is_empty()
    }

    /// What Accept writes.
    pub fn changes(&self) -> Vec<DrawingTransaction> {
        let Steps { now, opened, .. } = &self.choices;
        let id = self.id;
        if self.new {
            let Choice { text, at } = now.clone();
            let note = Note { id, at, text };
            let sheet = self.sheet;
            return vec![DrawingTransaction::AddNote { sheet, note }];
        }
        let text = (now.text != opened.text).then(|| NoteChange::SetText(now.text.clone()));
        let place = (now.at != opened.at).then_some(NoteChange::SetPlace(now.at));
        (text.into_iter().chain(place))
            .map(|change| DrawingTransaction::EditNote { id, change })
            .collect()
    }

    pub const fn sheet(&self) -> Uuid {
        self.sheet
    }
}

/// Where a new note starts: on the left of `sheet` just above the title block, or above the notes
/// there, with room for two more lines.
#[must_use]
pub fn free_place(sheet: &Sheet) -> [Finite; 2] {
    let room = sheet.room();
    let x = room.low[0] + INSET;
    let taken = |y: f64| {
        (sheet.notes().iter()).any(|note| {
            let [left, top] = note.at.map(Finite::get);
            let bottom = note.text.lines().fold(top, |y, _| y - INSET);
            (left - x).abs() < INSET && y < top + INSET && y > bottom
        })
    };
    let mut y = 2.0f64.mul_add(INSET, room.low[1]);
    while taken(y) && y < room.high[1] - INSET {
        y += INSET;
    }
    [x, y].map(fine)
}

impl DrawingWorkspace {
    /// Opens the dialog for a new note.
    pub(crate) fn add_note(&mut self, cx: &mut Cx<'_>) {
        if self.busy() {
            return;
        }
        let Some(sheet) = self.sheet(&cx.read()) else {
            return;
        };
        let choice = Choice {
            text: String::new(),
            at: free_place(sheet),
        };
        self.open_note(cx, Uuid::new_v4(), sheet.id, true, choice);
    }

    /// Opens the dialog of the note `id`.
    pub(crate) fn edit_note(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        if self.busy() {
            return;
        }
        let drawing = Self::drawing(cx.view, self.data);
        let holds = |sheet: &&Sheet| sheet.notes().iter().any(|note| note.id == id);
        let (Some(note), Some(sheet)) = (
            drawing.note(id),
            drawing.sheets().iter().find(holds).map(|sheet| sheet.id),
        ) else {
            return;
        };
        let choice = Choice {
            text: note.text.clone(),
            at: note.at,
        };
        self.open_note(cx, id, sheet, false, choice);
    }

    fn open_note(&mut self, cx: &mut Cx<'_>, id: Uuid, sheet: Uuid, new: bool, choice: Choice) {
        self.dialog = Some(Dialog::Note(NoteDialog {
            id,
            sheet,
            new,
            choices: Steps::new(choice),
            typing: None,
            focus: new,
        }));
        cx.request(workspace::Request::ShowView);
    }

    /// Puts the keyboard into the first line of a new note once.
    pub(crate) fn focus_note(&mut self) -> iced::Task<Message> {
        if let Some(Dialog::Note(dialog)) = &mut self.dialog {
            if std::mem::take(&mut dialog.focus) {
                return icara::system_keyboard::focus(FIRST);
            }
        }
        iced::Task::none()
    }

    /// The inputs of the dialog, and what it says below them.
    pub(crate) fn note_body(
        dialog: &NoteDialog,
    ) -> (Element<'_, Message>, Option<Element<'_, Message>>) {
        let text = &dialog.choices.now.text;
        let written: Vec<_> = text.split('\n').collect();
        // One more than it has, for the next one.
        let count = (written.len() + usize::from(!text.is_empty())).max(1);
        let count = count.min(LINES.len().max(written.len()));
        let fields = (0..count).map(|line| {
            let name = LINES.get(line).copied().unwrap_or("Line");
            let words = written.get(line).copied().unwrap_or_default();
            let field = icara::text_field(name, words, "", move |typed| {
                Message::Dialog(DialogMessage::Note(line, typed))
            })
            .on_submit(Message::Confirm);
            let field = if line == 0 { field.id(FIRST) } else { field };
            field.into()
        });
        let hint = if dialog.is_empty() && !dialog.new {
            "Type a text, or delete the note."
        } else {
            "Click on the sheet to put it there."
        };
        let missing = missing_letters(&text.replace('\n', " "));
        (
            column![Column::with_children(fields).spacing(8)].into(),
            lines(std::iter::once(hint.to_owned()).chain(missing)),
        )
    }
}

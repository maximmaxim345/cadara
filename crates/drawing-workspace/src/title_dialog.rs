//! The Title block dialog: the texts of the title block of a sheet.

use crate::boundary::DialogMessage;
use crate::dialog::{Dialog, Steps};
use crate::{Cx, DrawingWorkspace, Message, ViewCx};
use drawing_module::{DrawingTransaction, SheetChange, TitleBlock, TitleField};
use iced::widget::Column;
use iced::Element;
use uuid::Uuid;
use workspace::Read;

pub const FIELDS: [(&str, TitleField); 5] = [
    ("Title", TitleField::Title),
    ("Number", TitleField::Number),
    ("Author", TitleField::Author),
    ("Date", TitleField::Date),
    ("Material", TitleField::Material),
];

/// How many letters a text takes, more than its place in the title block shows.
const LONGEST: usize = 100;

#[derive(Debug)]
pub struct TitleDialog {
    pub id: Uuid,
    pub choices: Steps<TitleBlock>,
    /// The field typed into last, whose typing is one step.
    typing: Option<TitleField>,
}

impl TitleDialog {
    /// Takes the new `text` of `field`, cut to its longest. A full one takes no more letters.
    pub fn type_in(&mut self, field: TitleField, mut text: String) {
        if let Some((end, _)) = text.char_indices().nth(LONGEST) {
            if self.is_full(field) {
                return;
            }
            text.truncate(end);
        }
        if self.typing.replace(field) != Some(field) {
            self.choices.end_typing();
        }
        let mut block = self.choices.now.clone();
        block[field] = text;
        self.choices.type_in(Some(block));
    }

    pub fn step(&mut self, redo: bool) -> bool {
        self.typing = None;
        self.choices.step(redo)
    }

    /// What Accept writes.
    pub fn changes(&self) -> Vec<DrawingTransaction> {
        let Steps { now, opened, .. } = &self.choices;
        (FIELDS.into_iter())
            .filter(|(_, field)| now[*field] != opened[*field])
            .map(|(_, field)| DrawingTransaction::EditSheet {
                id: self.id,
                change: SheetChange::SetTitle {
                    field,
                    text: now[field].clone(),
                },
            })
            .collect()
    }

    /// The changed texts, one on each line.
    pub fn typed(&self) -> String {
        let Steps { now, opened, .. } = &self.choices;
        let changed = FIELDS.map(|(_, field)| field);
        let changed = changed
            .iter()
            .filter(|field| now[**field] != opened[**field]);
        let texts: Vec<_> = changed.map(|field| now[*field].as_str()).collect();
        texts.join("\n")
    }

    fn is_full(&self, field: TitleField) -> bool {
        self.choices.now[field].chars().count() >= LONGEST
    }

    /// Says which field takes no more letters.
    pub fn full(&self) -> Option<String> {
        let (name, _) = (FIELDS.into_iter()).find(|(_, field)| self.is_full(*field))?;
        Some(format!("{name} takes up to {LONGEST} letters."))
    }

    /// Says which letters the drawing can't show.
    pub fn missing(&self) -> Option<String> {
        let texts = FIELDS.map(|(_, field)| self.choices.now[field].as_str());
        missing_letters(&texts.concat())
    }
}

/// Says which letters of `words` a drawing can't show.
pub fn missing_letters(words: &str) -> Option<String> {
    let missing = model_io::font::missing(words);
    (!missing.is_empty()).then(|| {
        let letters: Vec<_> = missing.iter().take(5).map(char::to_string).collect();
        format!(
            "The font of drawings has no {}, so an empty box stands there.",
            letters.join(" ")
        )
    })
}

impl DrawingWorkspace {
    /// Opens the dialog of the title block of the sheet on screen.
    pub(crate) fn edit_title(&mut self, cx: &mut Cx<'_>) {
        if self.busy() {
            return;
        }
        let Some(sheet) = self.sheet(&cx.read()) else {
            return;
        };
        self.dialog = Some(Dialog::Title(TitleDialog {
            id: sheet.id,
            choices: Steps::new(sheet.title.clone()),
            typing: None,
        }));
        cx.request(workspace::Request::ShowView);
    }

    pub(crate) fn title_body<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        dialog: &'a TitleDialog,
    ) -> Element<'a, Message> {
        let rows = FIELDS.map(|(name, field)| {
            let empty = match field {
                TitleField::Title => self.document_name(cx),
                _ => String::new(),
            };
            icara::text_field(name, &dialog.choices.now[field], empty, move |text| {
                Message::Dialog(DialogMessage::Title(field, text))
            })
            .on_submit(Message::Confirm)
            .into()
        });
        Column::with_children(rows).spacing(8).into()
    }
}

//! Inserting other documents of the project: the source picker and the
//! messages of an insert's dialog.

use crate::{App, Message};
use modeling_module::operation::insert::{Insert, Placement};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use uuid::Uuid;

/// The name a step shows: an unnamed insert follows its source document's name.
pub fn step_title(view: &project::ProjectView, step: &Step) -> String {
    match &step.operation {
        ModelingOperation::Insert(insert) if step.name.is_empty() => source_name(view, insert),
        _ => step.name.clone(),
    }
}

fn source_name(view: &project::ProjectView, insert: &Insert) -> String {
    view.open_document(insert.source)
        .map_or_else(|| "Missing document".into(), |d| d.name().into_owned())
}

impl App {
    pub(crate) fn step_title(&self, step: &Step) -> String {
        step_title(&self.project_view, step)
    }

    pub(crate) fn insert_source_name(&self, insert: &Insert) -> String {
        source_name(&self.project_view, insert)
    }

    pub(crate) fn update_inserts(&mut self, message: &Message) {
        match message {
            Message::PickInsertSource(source) => {
                self.insert_picker = false;
                let before = self.new_step_position();
                // The first part of a document without its own parts holds still.
                let grounded = !self.steps().iter().any(|s| {
                    matches!(
                        s.operation,
                        ModelingOperation::Insert(_)
                            | ModelingOperation::Extrude(_)
                            | ModelingOperation::Revolve(_)
                            | ModelingOperation::Sweep(_)
                            | ModelingOperation::Loft(_)
                    )
                });
                self.add_draft_step(
                    ModelingOperation::Insert(Insert {
                        source: *source,
                        placement: Placement::default(),
                        grounded,
                    }),
                    Uuid::new_v4(),
                    String::new(),
                    before,
                    &crate::draft::Preselection::default(),
                );
            }
            Message::CloseInsertPicker => self.insert_picker = false,
            Message::ToggleInsertGrounded => self.edit_draft(|op| {
                if let ModelingOperation::Insert(insert) = op {
                    insert.grounded = !insert.grounded;
                }
            }),
            _ => {}
        }
    }

    /// Dialog listing the documents that can be inserted into the one on screen.
    pub(crate) fn insert_picker(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, text};
        let users = modeling_workspace::inserts::users_of(&self.project_view, self.document_id);
        let mut documents: Vec<(String, project::DocumentId)> = self
            .project_view
            .documents()
            .map(|d| (d.name().into_owned(), d.id))
            .collect();
        documents.sort();
        let mut list = column![].spacing(3);
        for (name, id) in documents {
            let (label, pickable) = if id == self.document_id {
                (format!("{name} (this document)"), false)
            } else if users.contains(&id) {
                (format!("{name} (inserts this document)"), false)
            } else {
                (name, true)
            };
            list = list.push(
                icara::tool_button(
                    label,
                    false,
                    pickable.then_some(Message::PickInsertSource(id)),
                )
                .width(iced::Length::Fill),
            );
        }
        icara::dialog(
            "Insert",
            column![
                text("Pick the document to insert.").size(12),
                list,
                icara::pill_button("Cancel", Some(Message::CloseInsertPicker)),
            ]
            .spacing(8),
        )
        .width(icara::DIALOG_WIDTH)
        .into()
    }
}

//! Inserting other documents of the project: the source picker and the
//! messages of an insert's dialog.

use crate::{App, Message};
use modeling_module::operation::insert::{Insert, InsertTarget, Placement};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::session_data::SessionChange;
use modeling_module::topo::name::NameTag;
use modeling_workspace::viewport::manipulator::{Handle, Manipulator};
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{FolderPath, Path as DocPath};
use std::collections::BTreeSet;
use uuid::Uuid;

/// The name a step shows: an unnamed insert follows its source document's name,
/// numbered in timeline order when `steps` insert that document more than once.
pub fn step_title(view: &project::ProjectView, steps: &[Step], step: &Step) -> String {
    match &step.operation {
        ModelingOperation::Insert(insert) if step.name.is_empty() => {
            let name = source_name(view, insert);
            let instances: Vec<Uuid> = steps
                .iter()
                .filter(|s| {
                    matches!(&s.operation, ModelingOperation::Insert(other) if other.source == insert.source)
                })
                .map(|s| s.id)
                .collect();
            match instances.iter().position(|id| *id == step.id) {
                Some(index) if instances.len() > 1 => format!("{name} {}", index + 1),
                _ => name,
            }
        }
        _ => step.name.clone(),
    }
}

fn source_name(view: &project::ProjectView, insert: &Insert) -> String {
    view.open_document(insert.source)
        .map_or_else(|| "Missing document".into(), |d| d.name().into_owned())
}

impl App {
    pub(crate) fn step_title(&self, step: &Step) -> String {
        let mut steps = Vec::new();
        if matches!(step.operation, ModelingOperation::Insert(_)) {
            steps = self.steps();
            if let Some(draft) = self.draft() {
                draft.splice_into(&mut steps);
            }
        }
        step_title(&self.project_view, &steps, step)
    }

    pub(crate) fn insert_source_name(&self, insert: &Insert) -> String {
        source_name(&self.project_view, insert)
    }

    pub(crate) fn update_inserts(&mut self, message: &Message) {
        match message {
            Message::PickInsertSource(source) => {
                if self.draft().is_some() || self.insertable(*source).is_err() {
                    return;
                }
                self.insert_picker = None;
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
                let placement = self.new_insert_placement(*source);
                self.add_draft_step(
                    ModelingOperation::Insert(Insert {
                        source: *source,
                        placement,
                        grounded,
                        target: InsertTarget::Whole,
                    }),
                    Uuid::new_v4(),
                    String::new(),
                    before,
                    &crate::draft::Preselection::default(),
                );
            }
            Message::CloseInsertPicker => self.insert_picker = None,
            Message::ToggleInsertGrounded => self.edit_draft(|op| {
                if let ModelingOperation::Insert(insert) = op {
                    insert.grounded = !insert.grounded;
                }
            }),
            _ => {}
        }
    }

    /// Opens the placement of the insert a picked face or edge belongs to.
    pub(crate) fn move_picked_insert(&mut self) {
        if self.draft().is_some() {
            return;
        }
        let picked = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| {
                s.selected
                    .iter()
                    .find(|p| p.name.tag == NameTag::Inserted)
                    .map(|p| p.name.step)
            });
        if let Some(step) = picked.and_then(|id| self.step(id)) {
            self.open_edit_draft(step);
        }
    }

    /// Shows the manipulator on the drafted insert unless it is grounded.
    pub(crate) fn sync_manipulator(&self) {
        let drafted = self.draft().and_then(|d| match &d.step.operation {
            ModelingOperation::Insert(insert) if !insert.grounded => Some(Manipulator {
                step: d.step.id,
                placement: insert.placement,
            }),
            _ => None,
        });
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if drafted.is_none() {
                    s.manipulator_drag = None;
                    s.manipulator_hover = None;
                }
                s.manipulator = drafted;
            });
    }

    /// Moves the drafted insert where the manipulator was dragged, one draft undo step per drag.
    pub(crate) fn apply_manipulator_moves(&mut self) {
        let Some(moved) = self
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.manipulator_moved.take())
            .flatten()
        else {
            return;
        };
        if self.draft().map(|d| d.step.id) != Some(moved.step) {
            return;
        }
        if moved.first {
            self.commit_session(SessionChange::CheckpointDraft);
            self.load_numbers();
            self.placement_dragged = true;
        }
        self.edit_draft(|op| {
            if let ModelingOperation::Insert(insert) = op {
                insert.placement = moved.placement;
            }
        });
    }

    /// The value of the manipulator drag next to the cursor.
    pub(crate) fn manipulator_label(&self) -> Option<iced::Element<'_, Message>> {
        let state = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?;
        let drag = state.manipulator_drag.as_ref()?;
        let value = crate::numbers::format_value(drag.value);
        let sign = if drag.value > 0.0 { "+" } else { "" };
        let label = match drag.handle {
            Handle::Ring(_) => format!("{sign}{value}\u{b0}"),
            Handle::Arrow(_) | Handle::Center => format!("{sign}{value} mm"),
        };
        let bounds = self.viewport.bounds();
        let at = state.cursor_position;
        Some(
            iced::widget::container(icara::theme::tip(label))
                .padding(iced::Padding {
                    top: bounds.y + at.y + 18.0,
                    left: bounds.x + at.x + 14.0,
                    right: 0.0,
                    bottom: 0.0,
                })
                .into(),
        )
    }

    /// Placement of a new insert of `source` beside the parts at the timeline cursor, hidden ones too.
    fn new_insert_placement(&self, source: project::DocumentId) -> Placement {
        use modeling_module::operation::insert::InsertSource;
        let inserts = modeling_workspace::inserts::ProjectInserts::of_view(
            &self.project_view,
            self.document_id,
        );
        let Ok(source) = inserts.built(source) else {
            return Placement::default();
        };
        let session = modeling_module::session_data::SessionData {
            hidden_parts: std::collections::BTreeSet::new(),
            ..self.session().clone()
        };
        let scene = self
            .project_view
            .open_data_by_id::<modeling_module::ModelingModule>(self.data_uuid)
            .expect("the open document holds its modeling data")
            .persistent
            .build_session_with(&session, &inserts);
        modeling_workspace::inserts::placement_beside(&scene, &source)
    }

    /// Opens the document picker of a new insert, with `selected` as its row.
    pub(crate) fn open_insert_picker(&mut self, selected: Option<project::DocumentId>) {
        self.insert_picker = Some(InsertPicker {
            selected: selected.filter(|d| self.insertable(*d).is_ok()),
            ..InsertPicker::default()
        });
        if let Some(path) = self.project_path().map(std::path::Path::to_path_buf) {
            self.refresh_missing_thumbnails_in(&path);
        }
    }

    /// Why `document` can't be inserted into the one on screen.
    fn insertable(&self, document: project::DocumentId) -> Result<(), String> {
        if document == self.document_id {
            return Err("A document can't be inserted into itself".into());
        }
        if modeling_workspace::inserts::users_of(&self.project_view, self.document_id)
            .contains(&document)
        {
            let name = self
                .project_view
                .open_document(document)
                .map(|d| d.name().into_owned())
                .unwrap_or_default();
            return Err(format!("{name} already uses this document"));
        }
        Ok(())
    }

    pub(crate) fn update_insert_picker(&mut self, message: PickerMessage) {
        match message {
            PickerMessage::Open(selected) => self.open_insert_picker(selected),
            PickerMessage::Select(Some(d)) if self.insertable(d).is_err() => {}
            PickerMessage::Select(selected) => {
                if let Some(picker) = self.insert_picker.as_mut() {
                    picker.selected = selected;
                }
            }
            PickerMessage::Filter(filter) => {
                let needle = filter.to_lowercase();
                let shown = |d: project::DocumentId| {
                    self.project_view
                        .open_document(d)
                        .is_some_and(|d| d.name().to_lowercase().contains(&needle))
                };
                let hidden = self
                    .insert_picker
                    .as_ref()
                    .and_then(|p| p.selected)
                    .is_some_and(|d| !shown(d));
                if let Some(picker) = self.insert_picker.as_mut() {
                    picker.filter = filter;
                    if hidden {
                        picker.selected = None;
                    }
                }
            }
            PickerMessage::ToggleFolder(folder) => {
                if let Some(picker) = self.insert_picker.as_mut() {
                    if !picker.expanded.remove(&folder) {
                        picker.expanded.insert(folder);
                    }
                }
            }
        }
    }

    /// Wide dialog showing the project's tree of documents to insert, with a preview.
    pub(crate) fn insert_picker(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{column, container, row, scrollable, space, text};
        let picker = self.insert_picker.as_ref()?;
        let project = self
            .project_path()
            .map(crate::home::project_name)
            .unwrap_or_default();
        let mut rows = Vec::new();
        if picker.filter.is_empty() {
            self.picker_children(picker, &FolderPath::Root, 0, &mut rows);
        } else {
            let filter = picker.filter.to_lowercase();
            let mut docs: Vec<_> = self
                .project_view
                .documents()
                .filter(|d| d.name().to_lowercase().contains(&filter))
                .map(|d| {
                    let folder = d.path().map_or(FolderPath::Root, DocPath::parent);
                    (d.name().into_owned(), d.id, folder)
                })
                .collect();
            docs.sort_by(|a, b| a.0.cmp(&b.0));
            for (name, id, folder) in docs {
                let location = crate::ui::library::folder_names(&folder).join(" / ");
                rows.push(self.picker_document_row(picker, id, name, 0, location));
            }
        }
        let preview: iced::Element<'_, Message> = picker.selected.map_or_else(
            || {
                text("Select a document to see it here.")
                    .size(12)
                    .color(icara::theme::DISABLED_INK)
                    .into()
            },
            |id| {
                let name = self
                    .project_view
                    .open_document(id)
                    .map(|d| d.name().into_owned())
                    .unwrap_or_default();
                column![self.document_preview(id, 220.0, 150.0), text(name).size(14)]
                    .spacing(8)
                    .align_x(iced::Alignment::Center)
                    .into()
            },
        );
        let filter = container(icara::search_field(
            INSERT_FILTER_ID,
            "Filter documents",
            &picker.filter,
            |t| Message::InsertPicker(PickerMessage::Filter(t)),
            picker.selected.map_or_else(
                || Message::InsertPicker(PickerMessage::Filter(picker.filter.clone())),
                Message::PickInsertSource,
            ),
            None,
        ))
        .width(220);
        let body = column![
            row![
                text(project).size(13),
                space().width(iced::Length::Fill),
                filter
            ]
            .align_y(iced::Alignment::Center),
            row![
                scrollable(column(rows).spacing(2))
                    .height(320)
                    .width(iced::Length::Fill),
                container(preview).width(240).center_x(240),
            ]
            .spacing(12),
            icara::dialog_footer(
                ("Cancel", Some(Message::CloseInsertPicker)),
                ("Insert", picker.selected.map(Message::PickInsertSource)),
            ),
        ]
        .spacing(10);
        Some(
            container(icara::shield(icara::dialog("Insert", body).width(720)))
                .center(iced::Length::Fill)
                .into(),
        )
    }

    /// Rows of the folders and documents directly in `parent`, and of every expanded folder below it.
    fn picker_children(
        &self,
        picker: &InsertPicker,
        parent: &FolderPath,
        depth: usize,
        rows: &mut Vec<iced::Element<'static, Message>>,
    ) {
        let view = &self.project_view;
        for folder in view.folders().into_iter().filter(|f| f.parent() == *parent) {
            let expanded = picker.expanded.contains(&folder);
            let toggle = Message::InsertPicker(PickerMessage::ToggleFolder(folder.clone()));
            rows.push(icara::file_row(icara::FileRow {
                depth,
                lead: icara::RowLead::Folder {
                    expanded,
                    on_toggle: toggle.clone(),
                },
                name: iced::widget::text(folder.get_name().into_owned())
                    .size(14)
                    .into(),
                meta: String::new(),
                selected: false,
                highlighted: false,
                on_press: toggle.clone(),
                // A double click also sends two presses, so a third toggle nets one.
                on_double_click: toggle.clone(),
                on_right_press: toggle,
            }));
            if expanded {
                self.picker_children(picker, &FolderPath::Path(folder), depth + 1, rows);
            }
        }
        let mut docs: Vec<_> = view
            .documents()
            .filter(|d| d.path().map_or(FolderPath::Root, DocPath::parent) == *parent)
            .map(|d| (d.name().into_owned(), d.id))
            .collect();
        docs.sort();
        for (name, id) in docs {
            rows.push(self.picker_document_row(picker, id, name, depth, String::new()));
        }
    }

    fn picker_document_row(
        &self,
        picker: &InsertPicker,
        id: project::DocumentId,
        name: String,
        depth: usize,
        meta: String,
    ) -> iced::Element<'static, Message> {
        let blocked = self.insertable(id).err();
        let name = iced::widget::text(name)
            .size(14)
            .color(if blocked.is_some() {
                icara::theme::DISABLED_INK
            } else {
                icara::theme::INK
            });
        let row = icara::file_row(icara::FileRow {
            depth,
            lead: icara::RowLead::Document(self.document_preview(id, 64.0, 40.0)),
            name: name.into(),
            meta,
            selected: picker.selected == Some(id),
            highlighted: false,
            on_press: Message::InsertPicker(PickerMessage::Select(Some(id))),
            on_double_click: Message::PickInsertSource(id),
            on_right_press: Message::InsertPicker(PickerMessage::Select(Some(id))),
        });
        match blocked {
            Some(reason) => icara::tooltip(row, reason),
            None => row,
        }
    }
}

const INSERT_FILTER_ID: &str = "insert-filter";

/// The open document picker of a new insert.
#[derive(Debug, Clone, Default)]
pub struct InsertPicker {
    pub selected: Option<project::DocumentId>,
    pub filter: String,
    pub expanded: BTreeSet<DocPath>,
}

#[derive(Debug, Clone)]
pub enum PickerMessage {
    Open(Option<project::DocumentId>),
    Select(Option<project::DocumentId>),
    Filter(String),
    ToggleFolder(DocPath),
}

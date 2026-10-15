//! Inserting other documents of the project: the source picker and the
//! messages of an insert's dialog.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::draft::DraftBatch;
use crate::part::numbers::{Input, Number, Unit};

use modeling_module::body::BodyId;
use modeling_module::expression::AngleUnit;
use modeling_module::operation::insert::{Insert, InsertTarget, Placement};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{PersistentData, Step};
use modeling_module::topo::name::NameTag;
use modeling_workspace::viewport::manipulator::{Handle, Manipulator};
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{FolderPath, Path as DocPath};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

/// The name a step shows, which for an unnamed insert follows its source.
pub fn step_title(
    view: &project::ProjectView,
    bodies: &SourceBodies,
    steps: &[Step],
    step: &Step,
) -> String {
    match &step.operation {
        ModelingOperation::Insert(insert) if step.name.is_empty() => {
            let mut name = source_name(view, insert);
            if let InsertTarget::Body(id) = &insert.target {
                let body = modeling_workspace::inserts::design_of(view, insert.source)
                    .and_then(|design| design.body_name(id))
                    .map(str::to_string)
                    .or_else(|| {
                        bodies
                            .of(view, insert.source)
                            .into_iter()
                            .find(|(b, _)| b == id)
                            .map(|(_, name)| name)
                    })
                    .unwrap_or_else(|| "Missing part".into());
                name = format!("{name} / {body}");
            }
            let instances: Vec<Uuid> = steps
                .iter()
                .filter(|s| {
                    matches!(&s.operation, ModelingOperation::Insert(other)
                        if other.source == insert.source && other.target == insert.target)
                })
                .map(|s| s.id)
                .collect();
            match instances.iter().position(|id| *id == step.id) {
                Some(index)
                    if instances.len() > 1 && name.ends_with(|c: char| c.is_ascii_digit()) =>
                {
                    format!("{name} ({})", index + 1)
                }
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

/// The bodies of each document built to its end, kept until a design the build read changes.
#[derive(Debug, Default)]
pub struct SourceBodies(RefCell<HashMap<project::DocumentId, Listing>>);

#[derive(Debug)]
struct Listing {
    read: Vec<(project::DocumentId, Option<PersistentData>)>,
    bodies: Vec<(BodyId, String)>,
    shapes: Vec<occara::shape::Shape>,
    /// Thumbnails of the bodies rendered so far.
    thumbnails: RefCell<HashMap<BodyId, iced::widget::image::Handle>>,
}

impl SourceBodies {
    /// The bodies of `document` in `view`, oldest first, with their default names.
    pub fn of(
        &self,
        view: &project::ProjectView,
        document: project::DocumentId,
    ) -> Vec<(BodyId, String)> {
        use modeling_workspace::inserts::design_of;
        if let Some(listing) = self.0.borrow().get(&document) {
            if listing
                .read
                .iter()
                .all(|(d, design)| design_of(view, *d) == design.as_ref())
            {
                return listing.bodies.clone();
            }
        }
        let root = design_of(view, document);
        let read = RefCell::new(vec![(document, root.cloned())]);
        let inserts = modeling_workspace::inserts::ViewInputs::new(
            document,
            |d| {
                let design = design_of(view, d).cloned();
                read.borrow_mut().push((d, design.clone()));
                design
            },
            |id| view.attachment(id).cloned(),
        );
        let built = root.map(|design| design.build_with(&inserts).bodies);
        drop(inserts);
        let built = built.unwrap_or_default();
        let bodies: Vec<(BodyId, String)> = built
            .iter()
            .map(|b| (b.id.clone(), b.default_name()))
            .collect();
        self.0.borrow_mut().insert(
            document,
            Listing {
                read: read.into_inner(),
                bodies: bodies.clone(),
                shapes: built.into_iter().map(|b| b.shape).collect(),
                thumbnails: RefCell::default(),
            },
        );
        bodies
    }

    /// A thumbnail of `body` of `document`, rendered the first time it is asked for.
    pub fn thumbnail(
        &self,
        view: &project::ProjectView,
        document: project::DocumentId,
        body: &BodyId,
    ) -> Option<iced::widget::image::Handle> {
        self.of(view, document);
        let listings = self.0.borrow();
        let listing = listings.get(&document)?;
        if let Some(handle) = listing.thumbnails.borrow().get(body) {
            return Some(handle.clone());
        }
        let index = listing.bodies.iter().position(|(id, _)| id == body)?;
        let pixels = crate::thumbnails::render_shape(&listing.shapes[index])?;
        let handle = iced::widget::image::Handle::from_rgba(
            crate::ui::thumbnail::WIDTH,
            crate::ui::thumbnail::HEIGHT,
            pixels,
        );
        listing
            .thumbnails
            .borrow_mut()
            .insert(body.clone(), handle.clone());
        Some(handle)
    }
}

/// Insert messages, see `PartWorkspace::update_inserts`.
#[derive(Debug, Clone)]
pub enum InsertMessage {
    PickInsertSource(
        project::DocumentId,
        modeling_module::operation::insert::InsertTarget,
    ),
    CloseInsertPicker,
    /// Opens the placement of the picked insert in its dialog.
    MoveInsert,
    ToggleInsertGrounded,
}

impl PartWorkspace {
    pub(crate) fn step_title(cx: &ViewCx<'_>, step: &Step) -> String {
        let mut steps = Vec::new();
        if matches!(step.operation, ModelingOperation::Insert(_)) {
            steps = Self::steps(cx);
            if let Some(draft) = Self::draft(cx) {
                draft.splice_into(&mut steps);
            }
        }
        step_title(cx.view, &cx.shared.source_bodies, &steps, step)
    }

    pub(crate) fn insert_source_name(cx: &ViewCx<'_>, insert: &Insert) -> String {
        source_name(cx.view, insert)
    }

    pub(crate) fn update_inserts(&mut self, cx: &mut Cx<'_>, message: &InsertMessage) {
        match message {
            InsertMessage::PickInsertSource(source, target) => {
                if Self::draft(&cx.read()).is_some()
                    || Self::insertable(&cx.read(), *source).is_err()
                {
                    return;
                }
                self.insert_picker = None;
                let before = Self::new_step_position(&cx.read());
                // The first part of a document without its own parts holds still.
                let grounded = !Self::steps(&cx.read()).iter().any(|s| {
                    matches!(
                        s.operation,
                        ModelingOperation::Insert(_)
                            | ModelingOperation::Import(_)
                            | ModelingOperation::Extrude(_)
                            | ModelingOperation::Revolve(_)
                            | ModelingOperation::Sweep(_)
                            | ModelingOperation::Loft(_)
                    )
                });
                let placement = Self::new_insert_placement(&cx.read(), *source, target);
                self.add_draft_step(
                    cx,
                    ModelingOperation::Insert(Insert {
                        source: *source,
                        placement,
                        grounded,
                        target: target.clone(),
                    }),
                    Uuid::new_v4(),
                    String::new(),
                    before,
                    &crate::part::selection::Preselection::default(),
                );
            }
            InsertMessage::CloseInsertPicker => self.insert_picker = None,
            InsertMessage::ToggleInsertGrounded => self.edit_draft(cx, |op| {
                if let ModelingOperation::Insert(insert) = op {
                    insert.grounded = !insert.grounded;
                }
            }),
            InsertMessage::MoveInsert => self.move_picked_insert(cx),
        }
    }

    /// Opens the placement of the selected insert, or of the one a picked face or edge belongs to.
    pub(crate) fn move_picked_insert(&mut self, cx: &mut Cx<'_>) {
        if Self::draft(&cx.read()).is_some() {
            return;
        }
        let picked = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| {
                s.selected_part.or_else(|| {
                    s.selected
                        .iter()
                        .find(|p| p.name.tag == NameTag::Inserted)
                        .map(|p| p.name.step)
                })
            });
        if let Some(step) = picked.and_then(|id| Self::step(&cx.read(), id)) {
            self.open_edit_draft(cx, step);
        }
    }

    /// Shows the manipulator on the drafted insert unless it is grounded, the moved body or image.
    pub(crate) fn sync_manipulator(cx: &ViewCx<'_>) {
        let resolved = Self::draft(cx).and_then(|d| Self::persistent(cx).resolve(&d.step).ok());
        let drafted = resolved.and_then(|step| match step.operation {
            ModelingOperation::Insert(insert) if !insert.grounded => Some(Manipulator {
                step: step.id,
                placement: insert.placement,
                pivot: [0.0; 3],
                plane: None,
            }),
            ModelingOperation::Move(m) if m.body.is_some() => Some(Manipulator {
                step: step.id,
                placement: m.placement,
                pivot: m.pivot,
                plane: None,
            }),
            ModelingOperation::ReferenceImage(image) => {
                Self::image_manipulator(cx, step.id, &image)
            }
            _ => None,
        });
        let dialog = Self::dialog_cover(cx);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if drafted.is_none() {
                    s.manipulator_drag = None;
                    s.manipulator_hover = None;
                }
                // An image appears once its plane is picked, so it is framed then.
                if let Some(image) = drafted.filter(|m| {
                    m.plane.is_some() && s.manipulator.is_none_or(|old| old.step != m.step)
                }) {
                    s.fit_if_covered = Some((image.step, dialog));
                }
                s.manipulator = drafted;
            });
    }

    /// Moves the drafted insert where the manipulator was dragged, one draft undo step per drag.
    pub(crate) fn apply_manipulator_moves(&mut self, cx: &mut Cx<'_>) {
        let Some(moved) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.manipulator_moved.take())
            .flatten()
        else {
            return;
        };
        if Self::draft(&cx.read()).map(|d| d.step.id) != Some(moved.step) {
            return;
        }
        if moved.first {
            self.draft_batch = None;
            self.load_numbers();
        }
        let before = Self::draft(&cx.read())
            .and_then(|d| Self::persistent(&cx.read()).resolve(&d.step).ok())
            .map(|step| step.operation);
        self.edit_draft_in(cx, Some(DraftBatch::Placement), |op| match op {
            ModelingOperation::Insert(insert) => insert.placement = moved.placement,
            ModelingOperation::Move(m) => m.placement = moved.placement,
            ModelingOperation::ReferenceImage(image) => {
                let [x, y, _] = moved.placement.translation;
                image.center = [x, y];
                image.rotation_deg = moved.placement.rotation_deg[2];
            }
            _ => {}
        });
        // The dragged value replaces the expression of each placement number it changes.
        let after = Self::draft(&cx.read()).map(|d| d.step.operation.clone());
        if let (Some(before), Some(after)) = (before, after) {
            for number in Number::of(&after) {
                if number.get(&before) != number.get(&after) {
                    Self::set_step_expression(cx, moved.step, Input::Number(*number), None);
                }
            }
        }
    }

    /// The value of the manipulator or value handle drag next to the cursor.
    pub(crate) fn drag_label<'a>(cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        // The manipulator shows how far it moved, a value handle the value itself.
        let (unit, value, signed) = if let Some(drag) = &state.manipulator_drag {
            let unit = match drag.handle {
                Handle::Ring(_) => Unit::Degree,
                Handle::Arrow(_) | Handle::Center => Unit::Millimeter,
            };
            (unit, drag.value, true)
        } else {
            let drag = state.value_drag.as_ref()?;
            (drag.handle.number.unit(), drag.value, false)
        };
        let sign = if signed && value > 0.0 { "+" } else { "" };
        let value = Self::value_text(cx, unit, value);
        let units = Self::units(cx);
        let label = match (unit, units.angle) {
            (Unit::Degree, AngleUnit::Degree) => format!("{sign}{value}\u{b0}"),
            (Unit::Degree, AngleUnit::Radian) => format!("{sign}{value} rad"),
            _ => format!("{sign}{value} {}", units.length.suffix()),
        };
        let bounds = cx.viewport.bounds();
        let at = state.cursor_position;
        Some(
            iced::widget::container(icara::tip(label))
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
    fn new_insert_placement(
        cx: &ViewCx<'_>,
        source: project::DocumentId,
        target: &InsertTarget,
    ) -> Placement {
        use modeling_module::inputs::ProjectInputs;
        let inserts = modeling_workspace::inserts::ViewInputs::of_view(cx.view, cx.document);
        let Ok(source) = inserts.built(source).and_then(|b| target.select(b)) else {
            return Placement::default();
        };
        let session = modeling_module::session_data::SessionData {
            hidden_parts: std::collections::BTreeSet::new(),
            ..Self::session(cx).clone()
        };
        let scene = cx
            .view
            .open_data_by_id::<modeling_module::ModelingModule>(cx.data)
            .expect("the open document holds its modeling data")
            .persistent
            .build_session_with(&session, &inserts);
        modeling_workspace::inserts::placement_beside(&scene, &source)
    }

    /// Opens the document picker of a new insert, with `selected` as its row.
    pub(crate) fn open_insert_picker(
        &mut self,
        cx: &mut Cx<'_>,
        selected: Option<project::DocumentId>,
    ) {
        self.insert_picker = Some(InsertPicker {
            selected: selected
                .filter(|d| Self::insertable(&cx.read(), *d).is_ok())
                .map(|d| (d, InsertTarget::Whole)),
            ..InsertPicker::default()
        });
        cx.request(workspace::Request::Thumbnails);
    }

    /// The bodies of `document` built to its end, oldest first, named like its Parts panel.
    pub(crate) fn named_bodies(
        cx: &ViewCx<'_>,
        document: project::DocumentId,
    ) -> Vec<(BodyId, String)> {
        let Some(design) = modeling_workspace::inserts::design_of(cx.view, document) else {
            return Vec::new();
        };
        cx.shared
            .source_bodies
            .of(cx.view, document)
            .into_iter()
            .map(|(id, default)| {
                let name = design.body_name(&id).map_or(default, str::to_string);
                (id, name)
            })
            .collect()
    }

    /// Why `document` can't be inserted into the one on screen.
    fn insertable(cx: &ViewCx<'_>, document: project::DocumentId) -> Result<(), String> {
        if document == cx.document {
            return Err("A document can't be inserted into itself".into());
        }
        if modeling_workspace::inserts::users_of(cx.view, cx.document).contains(&document) {
            let name = cx
                .view
                .open_document(document)
                .map(|d| d.name().into_owned())
                .unwrap_or_default();
            return Err(format!("{name} already uses this document"));
        }
        Ok(())
    }

    pub(crate) fn update_insert_picker(&mut self, cx: &mut Cx<'_>, message: PickerMessage) {
        match message {
            PickerMessage::Open(selected) => self.open_insert_picker(cx, selected),
            PickerMessage::Select(Some((d, _))) if Self::insertable(&cx.read(), d).is_err() => {}
            PickerMessage::Select(selected) => {
                if let Some(picker) = self.insert_picker.as_mut() {
                    picker.selected = selected;
                }
            }
            PickerMessage::Filter(filter) => {
                let needle = filter.to_lowercase();
                let shown = |d: project::DocumentId| {
                    cx.view
                        .open_document(d)
                        .is_some_and(|d| d.name().to_lowercase().contains(&needle))
                };
                let hidden = self
                    .insert_picker
                    .as_ref()
                    .and_then(|p| p.selected.as_ref())
                    .is_some_and(|(d, _)| !shown(*d));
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

    /// The stored preview of the primary data of `document`.
    fn document_thumbnail<'a>(
        cx: &ViewCx<'a>,
        document: project::DocumentId,
    ) -> Option<&'a iced::widget::image::Handle> {
        let data = cx.view.open_document(document)?.primary();
        cx.thumbnails.get(&data)
    }

    /// Wide dialog showing the project's tree of documents to insert, with a preview.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn insert_picker<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        use iced::widget::{column, container, row, scrollable, space, text};
        let picker = self.insert_picker.as_ref()?;
        let project = crate::home::project_name(cx.path);
        let mut rows = Vec::new();
        if picker.filter.is_empty() {
            Self::picker_children(cx, picker, &FolderPath::Root, 0, &mut rows);
        } else {
            let filter = picker.filter.to_lowercase();
            let mut docs: Vec<_> = cx
                .view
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
                Self::picker_document_rows(cx, picker, id, name, 0, location, &mut rows);
            }
        }
        let preview: iced::Element<'_, Message> = picker.selected.clone().map_or_else(
            || {
                text("Select a document to see it here.")
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::DISABLED_INK)
                    .into()
            },
            |(id, target)| {
                let mut name = cx
                    .view
                    .open_document(id)
                    .map(|d| d.name().into_owned())
                    .unwrap_or_default();
                let preview = if let InsertTarget::Body(body) = target {
                    if let Some((_, body_name)) = Self::named_bodies(cx, id)
                        .into_iter()
                        .find(|(b, _)| *b == body)
                    {
                        name = format!("{name} / {body_name}");
                    }
                    let thumbnail = cx.shared.source_bodies.thumbnail(cx.view, id, &body);
                    icara::thumbnail(thumbnail.as_ref(), icara::Icon::Cube, 220.0, 150.0)
                } else {
                    icara::thumbnail(
                        Self::document_thumbnail(cx, id),
                        icara::Icon::Cube,
                        220.0,
                        150.0,
                    )
                };
                column![preview, text(name).size(icara::theme::TEXT_ROW)]
                    .spacing(8)
                    .align_x(iced::Alignment::Center)
                    .into()
            },
        );
        let filter = container(
            icara::search_field("Filter documents", &picker.filter)
                .id(INSERT_FILTER_ID)
                .on_input(|t| Message::InsertPicker(PickerMessage::Filter(t)))
                .on_submit(picker.selected.clone().map_or_else(
                    || Message::InsertPicker(PickerMessage::Filter(picker.filter.clone())),
                    |(d, t)| Message::Insert(InsertMessage::PickInsertSource(d, t)),
                )),
        )
        .width(220);
        let body = column![
            row![
                text(project).size(icara::theme::TEXT_BODY),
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
                (
                    "Cancel",
                    Some(Message::Insert(InsertMessage::CloseInsertPicker))
                ),
                (
                    "Insert",
                    picker
                        .selected
                        .clone()
                        .map(|(d, t)| Message::Insert(InsertMessage::PickInsertSource(d, t))),
                ),
            ),
        ]
        .spacing(10);
        Some(
            container(icara::shield(icara::panel("Insert", body).width(720)))
                .center(iced::Length::Fill)
                .into(),
        )
    }

    /// Rows of the folders and documents directly in `parent`, and of every expanded folder below it.
    fn picker_children(
        cx: &ViewCx<'_>,
        picker: &InsertPicker,
        parent: &FolderPath,
        depth: usize,
        rows: &mut Vec<iced::Element<'static, Message>>,
    ) {
        let view = &cx.view;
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
                    .size(icara::theme::TEXT_ROW)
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
                Self::picker_children(cx, picker, &FolderPath::Path(folder), depth + 1, rows);
            }
        }
        let mut docs: Vec<_> = view
            .documents()
            .filter(|d| d.path().map_or(FolderPath::Root, DocPath::parent) == *parent)
            .map(|d| (d.name().into_owned(), d.id))
            .collect();
        docs.sort();
        for (name, id) in docs {
            Self::picker_document_rows(cx, picker, id, name, depth, String::new(), rows);
        }
    }

    /// The row of a document, then one row per body when it is selected and has several.
    fn picker_document_rows(
        cx: &ViewCx<'_>,
        picker: &InsertPicker,
        id: project::DocumentId,
        name: String,
        depth: usize,
        meta: String,
        rows: &mut Vec<iced::Element<'static, Message>>,
    ) {
        let blocked = Self::insertable(cx, id).err();
        let name =
            iced::widget::text(name)
                .size(icara::theme::TEXT_ROW)
                .color(if blocked.is_some() {
                    icara::theme::DISABLED_INK
                } else {
                    icara::theme::INK
                });
        let row = icara::file_row(icara::FileRow {
            depth,
            lead: icara::RowLead::Document(icara::thumbnail(
                Self::document_thumbnail(cx, id),
                icara::Icon::Cube,
                64.0,
                40.0,
            )),
            name: name.into(),
            meta,
            selected: picker.selected == Some((id, InsertTarget::Whole)),
            highlighted: false,
            on_press: Message::InsertPicker(PickerMessage::Select(Some((id, InsertTarget::Whole)))),
            on_double_click: Message::Insert(InsertMessage::PickInsertSource(
                id,
                InsertTarget::Whole,
            )),
            on_right_press: Message::InsertPicker(PickerMessage::Select(Some((
                id,
                InsertTarget::Whole,
            )))),
        });
        rows.push(match blocked {
            Some(reason) => icara::tooltip(row, reason),
            None => row,
        });
        let bodies = match &picker.selected {
            Some((selected, _)) if *selected == id => Self::named_bodies(cx, id),
            _ => Vec::new(),
        };
        if bodies.len() < 2 {
            return;
        }
        for (body, body_name) in bodies {
            let target = InsertTarget::Body(body.clone());
            let select = Message::InsertPicker(PickerMessage::Select(Some((id, target.clone()))));
            rows.push(icara::file_row(icara::FileRow {
                depth: depth + 1,
                lead: icara::RowLead::Document(icara::thumbnail(
                    cx.shared
                        .source_bodies
                        .thumbnail(cx.view, id, &body)
                        .as_ref(),
                    icara::Icon::Cube,
                    64.0,
                    40.0,
                )),
                name: iced::widget::text(body_name.clone())
                    .size(icara::theme::TEXT_ROW)
                    .into(),
                meta: String::new(),
                selected: picker.selected == Some((id, target.clone())),
                highlighted: false,
                on_press: select.clone(),
                on_double_click: Message::Insert(InsertMessage::PickInsertSource(id, target)),
                on_right_press: select,
            }));
        }
    }
}

const INSERT_FILTER_ID: &str = "insert-filter";

/// The open document picker of a new insert.
#[derive(Debug, Clone, Default)]
pub struct InsertPicker {
    pub selected: Option<(project::DocumentId, InsertTarget)>,
    pub filter: String,
    pub expanded: BTreeSet<DocPath>,
}

#[derive(Debug, Clone)]
pub enum PickerMessage {
    Open(Option<project::DocumentId>),
    Select(Option<(project::DocumentId, InsertTarget)>),
    Filter(String),
    ToggleFolder(DocPath),
}

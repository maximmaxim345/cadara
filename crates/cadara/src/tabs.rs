//! Document tabs: several documents open at once, each keeping its own
//! viewport and editing state while another tab shows.

use crate::{home, App, Message};
use modeling_module::ModelingModule;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;
use workspace::Workspace;

/// Everything `App` holds about the document on screen, kept here while its tab is in the background.
// Dialog and panel flags are independent of each other.
#[allow(clippy::struct_excessive_bools)]
pub struct DocState {
    viewport: viewport::Viewport,
    data_uuid: project::DataId,
    document_id: project::DocumentId,
    doc_rename: Option<String>,
    selected_constraint: Option<Uuid>,
    selected_step: Option<Uuid>,
    rename_draft: String,
    value_input: String,
    pending_step: Option<Uuid>,
    active_field: Option<crate::selection::PickField>,
    read_picks: Option<crate::selection::PickSnapshot>,
    numbers: std::collections::BTreeMap<crate::numbers::Number, String>,
    numbers_edited: bool,
    draft_batch: Option<crate::draft::DraftBatch>,
    end_face_pending: bool,
    calibration: Option<crate::reference_images::CalibrationInput>,
    tree_selected: Option<Uuid>,
    body_selected: Option<modeling_module::body::BodyId>,
    tree_focused: bool,
    renaming: Option<crate::design_panel::Renaming>,
    menu: Option<(crate::design_panel::MenuTarget, iced::Point)>,
    insert_picker: Option<crate::inserts::InsertPicker>,
    section: Option<crate::section::SectionPanel>,
    measure: Option<crate::measure::MeasureTool>,
    plane_pick: Option<crate::sketch_plane::PlanePick>,
    offset_input: String,
    construction_armed: bool,
    sketch_notice: Option<crate::constraint_tool::SketchNotice>,
    prompt_blink: Option<iced::time::Instant>,
    dimension_edit: Option<crate::dimension::DimensionEdit>,
    sketch_pattern: Option<crate::sketch_patterns::PatternEdit>,
    hovered_glyph: Option<Uuid>,
    seen_sketch_clicks: u32,
    reorder_notice: Option<String>,
    confirm_delete_step: Option<Uuid>,
    params: crate::parameters::ParamsUi,
    restore_pending: bool,
    reframe_pending: bool,
}

impl DocState {
    /// Fresh state showing the primary data of `document_id`, `None` when it is not a design.
    pub fn new(
        view: &Arc<project::ProjectView>,
        cache: &Arc<model_cache::ModelCache>,
        document_id: project::DocumentId,
    ) -> Option<Self> {
        let document = view.open_document(document_id)?;
        let data_uuid = document
            .open_data_by_id::<ModelingModule>(document.primary())?
            .id;
        Some(Self {
            viewport: document_viewport(view, cache, data_uuid),
            data_uuid,
            document_id,
            doc_rename: None,
            selected_constraint: None,
            selected_step: None,
            rename_draft: String::new(),
            value_input: String::new(),
            pending_step: None,
            active_field: None,
            read_picks: None,
            numbers: std::collections::BTreeMap::new(),
            numbers_edited: false,
            draft_batch: None,
            end_face_pending: false,
            calibration: None,
            tree_selected: None,
            body_selected: None,
            tree_focused: false,
            renaming: None,
            menu: None,
            insert_picker: None,
            section: None,
            measure: None,
            plane_pick: None,
            offset_input: String::new(),
            construction_armed: false,
            sketch_notice: None,
            prompt_blink: None,
            dimension_edit: None,
            sketch_pattern: None,
            hovered_glyph: None,
            seen_sketch_clicks: 0,
            reorder_notice: None,
            confirm_delete_step: None,
            params: crate::parameters::ParamsUi::default(),
            restore_pending: true,
            reframe_pending: false,
        })
    }
}

/// The viewport of the design `data_uuid`, showing models from `cache`.
pub fn document_viewport(
    view: &Arc<project::ProjectView>,
    cache: &Arc<model_cache::ModelCache>,
    data_uuid: project::DataId,
) -> viewport::Viewport {
    let mut viewport = viewport::Viewport::new(view.clone());
    let workspace = modeling_workspace::ModelingWorkspace {
        data_uuid,
        cache: Arc::clone(cache),
    };
    // TODO: this should dynamically select the first fitting plugin
    viewport
        .pipeline
        .add_dynamic_plugin(workspace.viewport_plugins()[0].clone())
        .expect("a fresh pipeline accepts its first plugin");
    viewport
}

/// One open document tab.
pub struct Tab {
    /// Project folder holding the document.
    pub path: PathBuf,
    pub document_id: project::DocumentId,
    /// State of a tab in the background, `None` while it shows.
    parked: Option<DocState>,
}

/// Width the Projects tab takes before the document tabs.
const PROJECTS_TAB_SPACE: f32 = 130.0;
/// Space between tabs.
const TAB_GAP: f32 = 4.0;

/// Height of the row of tabs, without the strip's top padding.
pub const STRIP_HEIGHT: f32 = icara::tab::TAB_HEIGHT;

/// Tab strip interactions.
#[derive(Debug, Clone, Copy)]
pub enum TabMessage {
    Press(usize),
    Enter(usize),
    Release,
    Close(usize),
    CloseActive,
    DiscardAndClose,
    CancelClose,
    Cycle(bool),
    Jump(usize),
    CancelDrag,
    /// Wheel over the strip, `true` scrolls toward later tabs.
    Scroll(bool),
    /// New width of the strip.
    Resized(f32),
}

/// Tab strip state beyond the tabs themselves.
#[derive(Debug, Default)]
pub struct TabStrip {
    /// Tab being dragged, and the order before the drag for Esc.
    pub drag: Option<(usize, Vec<project::DocumentId>)>,
    /// Project folder and document of the tab waiting for the discard dialog.
    pub confirm_close: Option<(PathBuf, project::DocumentId)>,
    /// First tab shown when they do not all fit.
    pub first: usize,
    /// Width of the strip, as last laid out.
    width: f32,
}

impl TabStrip {
    /// Width of each of `count` document tabs, and how many of them fit.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "tab counts and pixel widths are small positive numbers"
    )]
    fn layout(&self, count: usize) -> (f32, usize) {
        let available = self.width - PROJECTS_TAB_SPACE;
        let width = (available / count.max(1) as f32 - TAB_GAP)
            .clamp(icara::tab::TAB_MIN_WIDTH, icara::tab::TAB_MAX_WIDTH);
        (width, ((available / (width + TAB_GAP)) as usize).max(1))
    }

    /// Moves the first shown tab just enough to show `active`.
    fn reveal(&mut self, active: Option<usize>, count: usize) {
        self.first = visible_start(self.first, active, self.layout(count).1, count);
    }
}

impl App {
    /// Swaps the per-document fields with `state`, the one list of what a tab keeps.
    const fn swap_doc_state(&mut self, state: &mut DocState) {
        use std::mem::swap;
        swap(&mut self.viewport, &mut state.viewport);
        swap(&mut self.data_uuid, &mut state.data_uuid);
        swap(&mut self.document_id, &mut state.document_id);
        swap(&mut self.doc_rename, &mut state.doc_rename);
        swap(
            &mut self.selected_constraint,
            &mut state.selected_constraint,
        );
        swap(&mut self.selected_step, &mut state.selected_step);
        swap(&mut self.rename_draft, &mut state.rename_draft);
        swap(&mut self.value_input, &mut state.value_input);
        swap(&mut self.pending_step, &mut state.pending_step);
        swap(&mut self.active_field, &mut state.active_field);
        swap(&mut self.read_picks, &mut state.read_picks);
        swap(&mut self.numbers, &mut state.numbers);
        swap(&mut self.numbers_edited, &mut state.numbers_edited);
        swap(&mut self.draft_batch, &mut state.draft_batch);
        swap(&mut self.end_face_pending, &mut state.end_face_pending);
        swap(&mut self.calibration, &mut state.calibration);
        swap(&mut self.tree_selected, &mut state.tree_selected);
        swap(&mut self.body_selected, &mut state.body_selected);
        swap(&mut self.tree_focused, &mut state.tree_focused);
        swap(&mut self.renaming, &mut state.renaming);
        swap(&mut self.menu, &mut state.menu);
        swap(&mut self.insert_picker, &mut state.insert_picker);
        swap(&mut self.section, &mut state.section);
        swap(&mut self.measure, &mut state.measure);
        swap(&mut self.plane_pick, &mut state.plane_pick);
        swap(&mut self.offset_input, &mut state.offset_input);
        swap(&mut self.construction_armed, &mut state.construction_armed);
        swap(&mut self.sketch_notice, &mut state.sketch_notice);
        swap(&mut self.prompt_blink, &mut state.prompt_blink);
        swap(&mut self.dimension_edit, &mut state.dimension_edit);
        swap(&mut self.sketch_pattern, &mut state.sketch_pattern);
        swap(&mut self.hovered_glyph, &mut state.hovered_glyph);
        swap(&mut self.seen_sketch_clicks, &mut state.seen_sketch_clicks);
        swap(&mut self.reorder_notice, &mut state.reorder_notice);
        swap(&mut self.params, &mut state.params);
        swap(&mut self.restore_pending, &mut state.restore_pending);
        swap(&mut self.reframe_pending, &mut state.reframe_pending);
        swap(
            &mut self.confirm_delete_step,
            &mut state.confirm_delete_step,
        );
    }

    /// Name of the committed new step waiting for Accept or Cancel in the tab at `index`.
    ///
    /// An open draft does not count, closing its tab keeps it.
    fn unfinished_step(&self, index: usize) -> Option<String> {
        let tab = self.tabs.get(index)?;
        let (data_uuid, pending) = tab
            .parked
            .as_ref()
            .map_or((self.data_uuid, self.pending_step), |state| {
                (state.data_uuid, state.pending_step)
            });
        let view = self.project_view_of(&tab.path)?;
        let data = view.open_data_by_id::<ModelingModule>(data_uuid)?;
        let steps = data.persistent.steps();
        let pending = pending?;
        steps
            .iter()
            .find(|s| s.id == pending)
            .map(|s| crate::inserts::step_title(view, &self.source_bodies, steps, s))
    }

    /// Drops the step waiting for Accept or Cancel, like Cancel does.
    fn discard_unfinished_step(&mut self) {
        let _ = self.update_tree(&Message::CancelStep);
    }

    /// Opens a document in a tab, or shows its tab when already open.
    pub(crate) fn open_tab(&mut self, path: &Path, document_id: project::DocumentId) {
        if let Some(index) = self
            .tabs
            .iter()
            .position(|t| t.path == path && t.document_id == document_id)
        {
            self.switch_tab(index);
            return;
        }
        if !self.ensure_open(path) {
            return;
        }
        let (Some(view), Some(cache)) = (
            self.project_view_of(path).cloned(),
            self.model_cache_of(path).cloned(),
        ) else {
            return;
        };
        let Some(state) = DocState::new(&view, &cache, document_id) else {
            self.report_file_error("This document holds no design to open.".into());
            return;
        };
        self.tabs.push(Tab {
            path: path.to_path_buf(),
            document_id,
            parked: Some(state),
        });
        self.switch_tab(self.tabs.len() - 1);
        self.restore_hidden();
    }

    /// Shows the tab at `index`, parking the one on screen.
    pub(crate) fn switch_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let (path, document) = (self.tabs[index].path.clone(), self.tabs[index].document_id);
        self.note_document_opened(&path, document);
        self.active_tab = home::ActiveTab::Document;
        if self.active_doc == Some(index) {
            return;
        }
        let Some(mut state) = self.tabs[index].parked.take() else {
            return;
        };
        if self.active_doc.is_some() {
            self.disarm_preview_guard();
        }
        self.save_view();
        self.refresh_shown_thumbnail();
        if !self.activate_project(&path) {
            self.tabs[index].parked = Some(state);
            return;
        }
        self.swap_doc_state(&mut state);
        // The parked tab misses the release of a drag in progress.
        state.viewport.state.with_plugin_state_mut(
            |s: &mut modeling_workspace::viewport::state::ModelingViewportState| {
                s.l_button_pressed = false;
                s.r_button_pressed = false;
                s.dragging = false;
                s.press_position = None;
                s.manipulator_drag = None;
                s.value_drag = None;
            },
        );
        if let Some(previous) = self.active_doc {
            self.tabs[previous].parked = Some(state);
        }
        self.active_doc = Some(index);
        self.tab_strip.reveal(self.active_doc, self.tabs.len());
        if self.draft().is_some_and(|d| d.preview) {
            self.arm_preview_guard();
        }
        self.viewport.update(self.project_view.clone());
        self.sync_retained_images();
    }

    /// Makes the open project at `path` the one the App fields edit, `false` when it is not open.
    fn activate_project(&mut self, path: &Path) -> bool {
        if self.project_path() == Some(path) {
            return true;
        }
        let Some(index) = self
            .open_projects
            .iter()
            .position(|p| p.autosave.path() == path)
        else {
            return false;
        };
        let incoming = self.open_projects.swap_remove(index);
        let project = std::mem::replace(&mut self.project, incoming.project);
        let view = std::mem::replace(&mut self.project_view, incoming.view);
        let cache = std::mem::replace(&mut self.model_cache, incoming.cache);
        if let Some(autosave) = self.autosave.replace(incoming.autosave) {
            self.open_projects.push(crate::project_io::OpenProject {
                project,
                view,
                cache,
                autosave,
            });
        }
        true
    }

    /// Replaces the App fields with an empty project that no tab shows.
    fn show_no_document(&mut self) {
        let (project, view, _, document_id) = Self::blank_project(&self.reg);
        let cache = Arc::new(model_cache::ModelCache::new());
        let mut state = DocState::new(&view, &cache, document_id)
            .expect("a blank project holds one part document");
        let project = std::mem::replace(&mut self.project, project);
        let old_view = std::mem::replace(&mut self.project_view, view);
        let old_cache = std::mem::replace(&mut self.model_cache, cache);
        if let Some(autosave) = self.autosave.take() {
            self.open_projects.push(crate::project_io::OpenProject {
                project,
                view: old_view,
                cache: old_cache,
                autosave,
            });
        }
        self.swap_doc_state(&mut state);
        self.active_doc = None;
        self.active_tab = home::ActiveTab::Projects;
    }

    /// Closes the tab at `index`, asking first about an unfinished step
    /// unless `discard` is set.
    pub(crate) fn close_tab(&mut self, index: usize, discard: bool) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let closing = (tab.path.clone(), tab.document_id);
        let unfinished = self.unfinished_step(index).is_some();
        if unfinished && !discard {
            self.tab_strip.confirm_close = Some(closing);
            return;
        }
        if unfinished {
            let shown = (
                self.active_doc.map(|a| self.tabs[a].document_id),
                self.active_tab,
            );
            self.switch_tab(index);
            self.discard_unfinished_step();
            self.remove_tab(index);
            if let Some(back) = self
                .tabs
                .iter()
                .position(|t| Some(t.document_id) == shown.0)
            {
                self.switch_tab(back);
            }
            self.active_tab = if self.active_doc.is_some() {
                shown.1
            } else {
                home::ActiveTab::Projects
            };
            return;
        }
        self.remove_tab(index);
    }

    /// Removes the tab at `index`, showing its right neighbor, else its left
    /// one, else no document.
    fn remove_tab(&mut self, index: usize) {
        let closing = &self.tabs[index];
        let (closing_path, closing_document) = (closing.path.clone(), closing.document_id);
        self.refresh_with_users(&closing_path, closing_document);
        if self.active_doc == Some(index) {
            self.disarm_preview_guard();
            self.save_view();
            let next = if index + 1 < self.tabs.len() {
                Some(index + 1)
            } else {
                index.checked_sub(1)
            };
            let was_showing = self.active_tab == home::ActiveTab::Document;
            match next {
                Some(next) => {
                    self.switch_tab(next);
                    if !was_showing {
                        self.active_tab = home::ActiveTab::Projects;
                    }
                }
                None => self.show_no_document(),
            }
        }
        self.tabs.remove(index);
        if let Some(active) = &mut self.active_doc {
            if *active > index {
                *active -= 1;
            }
        }
        self.tab_strip.reveal(self.active_doc, self.tabs.len());
        self.release_unused_projects();
    }

    /// Closes tabs whose document or data an undo or redo removed.
    pub(crate) fn close_vanished_tabs(&mut self) {
        while let Some(index) = (0..self.tabs.len()).find(|&i| {
            let tab = &self.tabs[i];
            let data_uuid = tab.parked.as_ref().map_or(self.data_uuid, |s| s.data_uuid);
            self.project_view_of(&tab.path).is_none_or(|view| {
                view.open_document(tab.document_id).is_none()
                    || view.open_data_by_id::<ModelingModule>(data_uuid).is_none()
            })
        }) {
            self.remove_tab(index);
        }
    }

    pub(crate) fn update_tabs(&mut self, message: TabMessage) {
        match message {
            TabMessage::Press(index) => {
                self.switch_tab(index);
                self.tab_strip.drag = Some((index, self.tab_order()));
            }
            TabMessage::Enter(index) => {
                let Some((dragged, _)) = &mut self.tab_strip.drag else {
                    return;
                };
                if *dragged == index || index >= self.tabs.len() {
                    return;
                }
                let from = *dragged;
                let tab = self.tabs.remove(from);
                self.tabs.insert(index, tab);
                *dragged = index;
                self.active_doc = self.active_doc.map(|a| moved_index(a, from, index));
                self.tab_strip.reveal(self.active_doc, self.tabs.len());
            }
            TabMessage::Release => self.tab_strip.drag = None,
            TabMessage::Close(index) => self.close_tab(index, false),
            TabMessage::CloseActive => {
                if self.active_tab == home::ActiveTab::Document {
                    if let Some(index) = self.active_doc {
                        self.close_tab(index, false);
                    }
                }
            }
            TabMessage::DiscardAndClose => {
                if let Some(index) = self.confirm_close_index() {
                    self.close_tab(index, true);
                }
                self.tab_strip.confirm_close = None;
            }
            TabMessage::CancelClose => self.tab_strip.confirm_close = None,
            TabMessage::Cycle(forward) => {
                let count = self.tabs.len() + 1;
                let current = match self.active_tab {
                    home::ActiveTab::Projects => 0,
                    home::ActiveTab::Document => self.active_doc.map_or(0, |a| a + 1),
                };
                let next = if forward {
                    (current + 1) % count
                } else {
                    (current + count - 1) % count
                };
                self.show_tab_slot(next);
            }
            TabMessage::Jump(slot) => self.show_tab_slot(slot),
            TabMessage::CancelDrag => self.cancel_tab_drag(),
            TabMessage::Resized(width) => {
                self.tab_strip.width = width;
                self.tab_strip.reveal(self.active_doc, self.tabs.len());
            }
            TabMessage::Scroll(later) => {
                let strip = &mut self.tab_strip;
                let last_start = self
                    .tabs
                    .len()
                    .saturating_sub(strip.layout(self.tabs.len()).1);
                strip.first = if later {
                    (strip.first + 1).min(last_start)
                } else {
                    strip.first.saturating_sub(1)
                };
            }
        }
    }

    /// Index of the tab waiting for the discard dialog.
    fn confirm_close_index(&self) -> Option<usize> {
        let (path, document) = self.tab_strip.confirm_close.as_ref()?;
        self.tabs
            .iter()
            .position(|t| t.path == *path && t.document_id == *document)
    }

    /// Shows the Projects tab for slot 0, otherwise document tab `slot - 1`.
    fn show_tab_slot(&mut self, slot: usize) {
        if slot == 0 {
            if self.active_tab == home::ActiveTab::Document {
                self.refresh_shown_thumbnail();
            }
            self.active_tab = home::ActiveTab::Projects;
            self.rescan();
        } else {
            self.switch_tab(slot - 1);
        }
    }

    fn tab_order(&self) -> Vec<project::DocumentId> {
        self.tabs.iter().map(|t| t.document_id).collect()
    }

    /// Esc during a tab drag puts the tabs back in their old order.
    fn cancel_tab_drag(&mut self) {
        let Some((_, order)) = self.tab_strip.drag.take() else {
            return;
        };
        let active = self.active_doc.map(|a| self.tabs[a].document_id);
        self.tabs
            .sort_by_key(|t| order.iter().position(|id| *id == t.document_id));
        self.active_doc = active.and_then(|id| self.tabs.iter().position(|t| t.document_id == id));
    }

    /// Name of a tab's document, read from its project.
    fn tab_name(&self, tab: &Tab) -> String {
        self.project_view_of(&tab.path)
            .and_then(|v| {
                v.open_document(tab.document_id)
                    .map(|d| d.name().into_owned())
            })
            .unwrap_or_default()
    }

    /// Tab label: the document name, marked while it keeps an open draft.
    fn tab_label(&self, tab: &Tab) -> String {
        let name = self.tab_name(tab);
        if self.keeps_draft(&tab.path, tab.document_id) {
            format!("{}{name}", crate::ui::library::KEPT_MARK)
        } else {
            name
        }
    }

    /// `Project / Folder` path of a tab, for its tooltip.
    fn tab_location(&self, tab: &Tab) -> String {
        let project = crate::home::project_name(&tab.path);
        let folder = self.project_view_of(&tab.path).and_then(|v| {
            v.open_document(tab.document_id)?
                .path()
                .map(project::Path::parent)
        });
        std::iter::once(project)
            .chain(folder.iter().flat_map(crate::ui::library::folder_names))
            .collect::<Vec<_>>()
            .join(" / ")
    }

    /// The Projects tab followed by every document tab.
    pub(crate) fn tab_bar(&self) -> iced::Element<'_, Message> {
        let on_projects = self.active_tab == home::ActiveTab::Projects;
        let entries: Vec<(String, String, bool, Option<iced::widget::image::Handle>)> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                (
                    self.tab_label(tab),
                    format!("{}\n{}", self.tab_name(tab), self.tab_location(tab)),
                    !on_projects && self.active_doc == Some(index),
                    self.thumbnails.handle(tab.document_id),
                )
            })
            .collect();
        let (width, fitting) = self.tab_strip.layout(entries.len());
        let start = self
            .tab_strip
            .first
            .min(entries.len().saturating_sub(fitting));
        let mut tabs = iced::widget::row![].spacing(TAB_GAP);
        for (index, (name, tip, active, handle)) in
            entries.iter().enumerate().skip(start).take(fitting)
        {
            tabs = tabs.push(icara::tooltip(
                icara::document_tab(
                    name.as_str(),
                    Message::Tab(TabMessage::Press(index)),
                    Message::Tab(TabMessage::Close(index)),
                )
                .lead(icara::thumbnail(handle.as_ref(), 26.0, 16.0))
                .active(*active)
                .width(width)
                .on_enter(Message::Tab(TabMessage::Enter(index))),
                tip.clone(),
            ));
        }
        let strip = iced::widget::row![
            icara::tab(
                "Projects",
                on_projects,
                Some(Message::Home(home::HomeMessage::Show))
            ),
            iced::widget::mouse_area(tabs).on_scroll(|delta| {
                let lines = match delta {
                    iced::mouse::ScrollDelta::Lines { x, y } => x + y,
                    iced::mouse::ScrollDelta::Pixels { x, y } => (x + y) / 40.0,
                };
                Message::Tab(TabMessage::Scroll(lines < 0.0))
            }),
        ]
        .spacing(TAB_GAP)
        .width(iced::Length::Fill);
        iced::widget::sensor(strip)
            .on_show(|size| Message::Tab(TabMessage::Resized(size.width)))
            .on_resize(|size| Message::Tab(TabMessage::Resized(size.width)))
            .into()
    }

    /// The "discard the open step?" dialog of a tab being closed.
    pub(crate) fn close_tab_dialog(&self) -> Option<iced::Element<'_, Message>> {
        let index = self.confirm_close_index()?;
        let tab = self.tabs.get(index)?;
        let step = self.unfinished_step(index).unwrap_or_else(|| "step".into());
        let body = iced::widget::column![
            iced::widget::text(format!(
                "{step} in {} is not accepted yet. Closing the tab discards it.",
                self.tab_name(tab)
            ))
            .size(icara::theme::TEXT_BODY),
            iced::widget::row![
                icara::pill_button("Cancel", Some(Message::Tab(TabMessage::CancelClose))),
                icara::pill_button(
                    "Discard and close",
                    Some(Message::Tab(TabMessage::DiscardAndClose))
                ),
            ]
            .spacing(8),
        ]
        .spacing(12);
        Some(
            iced::widget::container(icara::shield(
                icara::panel("Discard the open step?", body).width(420),
            ))
            .center(iced::Length::Fill)
            .into(),
        )
    }
}

/// Tab shortcuts that no focused field took, and the mouse release ending a tab drag.
pub fn subscription() -> iced::Subscription<Message> {
    use iced::keyboard::{key::Named, Event as Key, Key as K};
    iced::event::listen_with(|event, status, _window| {
        let message = match event {
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
                TabMessage::Release
            }
            iced::Event::Keyboard(Key::KeyPressed { key, modifiers, .. })
                if status == iced::event::Status::Ignored =>
            {
                let primary = modifiers.command() || modifiers.control();
                match key.as_ref() {
                    K::Named(Named::Escape) => TabMessage::CancelDrag,
                    K::Named(Named::Tab) if modifiers.control() => {
                        TabMessage::Cycle(!modifiers.shift())
                    }
                    K::Character("w") if primary => TabMessage::CloseActive,
                    K::Character(digit) if primary => {
                        TabMessage::Jump(digit.parse::<usize>().ok().filter(|d| *d > 0)?)
                    }
                    _ => return None,
                }
            }
            _ => return None,
        };
        Some(Message::Tab(message))
    })
}

/// First tab shown when `fitting` of `count` tabs fit: `first`, moved just
/// enough to keep the active tab in view.
fn visible_start(first: usize, active: Option<usize>, fitting: usize, count: usize) -> usize {
    let mut start = first.min(count.saturating_sub(fitting));
    if let Some(active) = active {
        if active < start {
            start = active;
        } else if active >= start + fitting {
            start = active + 1 - fitting;
        }
    }
    start
}

/// Where the tab at `index` lands after the tab at `from` moved to `to`.
const fn moved_index(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < index && index <= to {
        index - 1
    } else if to <= index && index < from {
        index + 1
    } else {
        index
    }
}

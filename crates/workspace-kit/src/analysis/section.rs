//! Section Analysis: planes cutting the view of the model, leaving the model unchanged.
//! The sections are saved per user, the panel edits one of them as a draft until Accept.

use crate::analysis::{Analysis, AnalysisMessage};

use glam::Vec3;
use iced::keyboard::{key::Named, Key};
use modeling_module::expression::Units;
use modeling_module::number::Unit;
use modeling_module::operation::sketch::Plane;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::section_view::{next_section_name, SectionChange, SectionPlane, SectionView};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
use module::DataSection;
use project::{DataId, ProjectView};
use scene::clip::MAX_CLIP_PLANES;
use std::sync::Arc;
use uuid::Uuid;

/// A module whose user data keeps sections.
pub trait UserSections: module::Module {
    fn sections(user: &Self::PersistentUserData) -> &[SectionView];
    fn set_sections(user: &mut Self::PersistentUserData, sections: Vec<SectionView>);
    fn section_change(change: SectionChange) -> <Self::PersistentUserData as DataSection>::Args;
}

impl UserSections for modeling_module::ModelingModule {
    fn sections(user: &Self::PersistentUserData) -> &[SectionView] {
        &user.sections
    }

    fn set_sections(user: &mut Self::PersistentUserData, sections: Vec<SectionView>) {
        user.sections = sections;
    }

    fn section_change(change: SectionChange) -> <Self::PersistentUserData as DataSection>::Args {
        modeling_module::persistent_user_data::UserChange::Section(change)
    }
}

impl UserSections for assembly_module::AssemblyModule {
    fn sections(user: &Self::PersistentUserData) -> &[SectionView] {
        &user.sections
    }

    fn set_sections(user: &mut Self::PersistentUserData, sections: Vec<SectionView>) {
        user.sections = sections;
    }

    fn section_change(change: SectionChange) -> <Self::PersistentUserData as DataSection>::Args {
        assembly_module::user_data::UserChange::Section(change)
    }
}

/// The open Section Analysis panel, drafting a new section or editing a saved one.
#[derive(Debug, Clone, PartialEq)]
pub struct SectionPanel {
    id: Uuid,
    name: String,
    plane: Option<SectionPlane>,
    /// Clicks in the view pick the plane.
    picking: bool,
    pub offset_input: String,
    /// Last valid offset in millimeters, kept while the field holds a typo.
    offset: f64,
    /// The camera position when the plane was set.
    eye: Vec3,
    flip: bool,
    /// The offset waits to put a newly set plane through the middle of the model.
    centering: bool,
    /// The section as the panel opened on it, to tell whether it changed.
    opened: Option<SectionView>,
}

impl SectionPanel {
    fn new(id: Uuid, name: String) -> Self {
        Self {
            id,
            name,
            plane: None,
            picking: true,
            offset_input: "0".into(),
            offset: 0.0,
            eye: Vec3::ZERO,
            flip: false,
            centering: false,
            opened: None,
        }
    }

    fn editing(section: &SectionView, units: Units) -> Self {
        let mut panel = Self {
            id: section.id,
            name: section.name.clone(),
            plane: Some(section.plane.clone()),
            picking: false,
            offset_input: crate::ui::numbers::value_text(units, Unit::Millimeter, section.offset),
            offset: section.offset,
            eye: Vec3::from(section.eye),
            flip: section.flip,
            centering: false,
            opened: None,
        };
        panel.opened = panel.section();
        panel
    }

    fn changed(&self) -> bool {
        self.section() != self.opened
    }

    /// The drafted section, `None` until it has a plane.
    fn section(&self) -> Option<SectionView> {
        Some(SectionView {
            id: self.id,
            name: self.name.clone(),
            plane: self.plane.clone()?,
            offset: self.offset,
            eye: self.eye.into(),
            flip: self.flip,
            shown: true,
        })
    }
}

/// What Esc did to the Section panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionEscape {
    NotOpen,
    /// It stopped picking a plane or closed the unchanged panel.
    BackedOut,
    /// The panel stays open, since only Cancel discards its changes.
    KeptChanges,
}

#[derive(Debug, Clone, Copy)]
pub enum SectionMessage {
    /// The toolbar button: opens the panel on a new section, or closes the open panel.
    Toggle,
    /// Cuts the open panel's section along an origin plane, opening the panel on a new one while closed.
    OnPlane(Plane),
    PickPlane,
    ToggleFlip,
    /// Saves the drafted section and closes the panel.
    Close,
    /// Closes the panel, leaving the saved sections as they were.
    Cancel,
    Edit(Uuid),
    ToggleShown(Uuid),
    Remove(Uuid),
    OpenMenu(Uuid, iced::Point),
    CloseMenu,
    /// The cursor moved over the row menu, which has no submenus.
    HoverMenu,
}

impl Analysis {
    /// Whether the Section Analysis panel is open.
    #[must_use]
    pub const fn section_shown(&self) -> bool {
        self.section.is_some()
    }

    /// The section the open Section panel edits.
    #[must_use]
    pub fn section_edited(&self) -> Option<Uuid> {
        self.section.as_ref().map(|s| s.id)
    }

    /// The sections that cut the view with `saved` as the saved ones, the most important first:
    /// the draft of the open panel, in place of the section it edits, then the shown ones.
    #[must_use]
    pub fn cutting_sections(&self, saved: &[SectionView]) -> Vec<SectionView> {
        let drafted = self.section.as_ref().and_then(SectionPanel::section);
        let edited = drafted.as_ref().map(|d| d.id);
        let shown = saved.iter().filter(|s| s.shown && Some(s.id) != edited);
        drafted.iter().chain(shown).cloned().collect()
    }

    /// Whether clicks in the view pick the section's plane.
    #[must_use]
    pub fn section_picking(&self) -> bool {
        self.section.as_ref().is_some_and(|s| s.picking)
    }

    /// The typed offset, for edits that rename what it refers to.
    pub fn section_offset_input_mut(&mut self) -> Option<&mut String> {
        self.section.as_mut().map(|s| &mut s.offset_input)
    }

    pub(crate) fn update_section(
        &mut self,
        viewport: &viewport::Viewport,
        sections: &[SectionView],
        units: Units,
        message: SectionMessage,
    ) {
        match message {
            SectionMessage::Toggle if self.section_shown() => self.hide_section_panel(viewport),
            SectionMessage::Toggle => self.open_section(viewport, sections, units, None),
            SectionMessage::OnPlane(plane) => {
                if !self.section_shown() {
                    self.open_section(viewport, sections, units, None);
                }
                self.set_section_plane(viewport, SectionPlane::World(plane));
            }
            SectionMessage::Edit(id) => {
                if self.section.as_ref().is_none_or(|s| s.id != id) {
                    self.open_section(viewport, sections, units, Some(id));
                }
            }
            SectionMessage::PickPlane => {
                let Some(panel) = &mut self.section else {
                    return;
                };
                panel.picking = !(panel.picking && panel.plane.is_some());
                set_plane_picking(viewport, panel.picking);
            }
            SectionMessage::ToggleFlip => {
                if let Some(panel) = &mut self.section {
                    panel.flip = !panel.flip;
                }
            }
            SectionMessage::Close => self.hide_section_panel(viewport),
            SectionMessage::Cancel => self.cancel_section(viewport),
            SectionMessage::ToggleShown(id) => {
                if let Some(section) = sections.iter().find(|s| s.id == id) {
                    self.section_changes.push(SectionChange::Set(SectionView {
                        shown: !section.shown,
                        ..section.clone()
                    }));
                }
            }
            SectionMessage::Remove(id) => {
                if self.section.as_ref().is_some_and(|s| s.id == id) {
                    self.cancel_section(viewport);
                }
                self.section_changes.push(SectionChange::Remove(id));
            }
            SectionMessage::OpenMenu(id, at) => self.section_menu = Some((id, at)),
            SectionMessage::CloseMenu => self.section_menu = None,
            SectionMessage::HoverMenu => {}
        }
        if !matches!(
            message,
            SectionMessage::OpenMenu(..) | SectionMessage::HoverMenu
        ) {
            self.section_menu = None;
        }
    }

    /// Shows the section offset in `units`.
    pub fn sync_section_offset(&mut self, units: Units) {
        if let Some(panel) = &mut self.section {
            panel.offset_input =
                crate::ui::numbers::value_text(units, Unit::Millimeter, panel.offset);
        }
    }

    /// The typed offset of the section.
    #[must_use]
    pub fn section_offset_input(&self) -> Option<&str> {
        self.section.as_ref().map(|s| s.offset_input.as_str())
    }

    /// The offset in mm the section cuts at.
    #[must_use]
    pub fn section_offset(&self) -> Option<f64> {
        self.section.as_ref().map(|s| s.offset)
    }

    /// Shows `text` in the offset field, cutting at `offset` mm unless it is `None` for a typo.
    pub fn set_section_offset(&mut self, text: String, offset: Option<f64>) {
        if let Some(panel) = &mut self.section {
            if let Some(offset) = offset {
                panel.offset = offset;
            }
            panel.offset_input = text;
        }
    }

    /// Opens the panel on the saved section `edit`, or on a new one picking its
    /// plane, saving the section the panel drafted so far.
    fn open_section(
        &mut self,
        viewport: &viewport::Viewport,
        sections: &[SectionView],
        units: Units,
        edit: Option<Uuid>,
    ) {
        self.hide_section_panel(viewport);
        let panel = match edit.and_then(|id| sections.iter().find(|s| s.id == id)) {
            Some(section) => SectionPanel::editing(section, units),
            None if edit.is_some() => return,
            None => SectionPanel::new(Uuid::new_v4(), next_section_name(sections)),
        };
        let datum = viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| s.view.selected_datums.first().copied())
            .filter(|_| edit.is_none());
        set_plane_picking(viewport, panel.picking);
        self.close_interference(viewport);
        self.section = Some(panel);
        if let Some(datum) = datum {
            self.set_section_plane(viewport, SectionPlane::Datum(datum));
            // Seeded from the view, the cut lies on the datum itself, not through the middle of the model.
            if let Some(panel) = &mut self.section {
                panel.centering = false;
            }
        }
    }

    /// Closes the panel, saving the drafted section when it has a plane.
    pub fn hide_section_panel(&mut self, viewport: &viewport::Viewport) {
        if let Some(section) = self.section.as_ref().and_then(SectionPanel::section) {
            self.section_changes.push(SectionChange::Set(section));
        }
        self.cancel_section(viewport);
    }

    /// Closes the panel without saving what it drafted.
    pub fn cancel_section(&mut self, viewport: &viewport::Viewport) {
        if let Some(panel) = self.section.take() {
            if panel.picking {
                set_plane_picking(viewport, false);
            }
        }
    }

    /// The `Select` button: closes Measure and the Section panel, `false` when the panel keeps its changes.
    pub fn disarm(&mut self, viewport: &viewport::Viewport) -> bool {
        self.close_measure(viewport);
        self.close_interference(viewport);
        if self.section.as_ref().is_some_and(SectionPanel::changed) {
            return false;
        }
        self.cancel_section(viewport);
        true
    }

    /// Esc on the panel: stops picking a new plane, then closes the panel
    /// unless it changed the section.
    pub fn escape_section(&mut self, viewport: &viewport::Viewport) -> SectionEscape {
        let Some(panel) = &mut self.section else {
            return SectionEscape::NotOpen;
        };
        if panel.picking && panel.plane.is_some() {
            panel.picking = false;
            set_plane_picking(viewport, false);
        } else if panel.changed() {
            return SectionEscape::KeptChanges;
        } else {
            self.cancel_section(viewport);
        }
        SectionEscape::BackedOut
    }

    /// Closes the section row menu, `false` when it was not open.
    pub const fn close_section_menu(&mut self) -> bool {
        self.section_menu.take().is_some()
    }

    fn set_section_plane(&mut self, viewport: &viewport::Viewport, plane: SectionPlane) {
        let eye = viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.view.camera.pos);
        if let (Some(panel), Some(eye)) = (&mut self.section, eye) {
            panel.plane = Some(plane);
            panel.eye = eye;
            panel.flip = false;
            panel.centering = true;
            panel.picking = false;
            set_plane_picking(viewport, false);
        }
    }

    /// Saves the section changes of the data on screen for this user, takes a
    /// plane clicked in the view, and shows the cut, closing the panel while `covered`.
    /// `built` builds the data to its end, the model a new plane cuts through the
    /// middle of, and `shown` the one the view shows, which a lost face or datum is missing from.
    pub fn sync_sections<M: UserSections, S>(
        &mut self,
        cx: &mut workspace::Context<'_, S>,
        covered: bool,
        units: Units,
        built: impl FnOnce(&Arc<ProjectView>, DataId) -> Option<Arc<BuiltModel>>,
        shown: impl FnOnce(&Arc<ProjectView>, DataId) -> Option<Arc<BuiltModel>>,
    ) {
        if covered {
            self.hide_section_panel(cx.viewport);
        }
        if self.section_picking() {
            if let Some(picked) = cx
                .viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.outbox
                        .take(|request| match request {
                            ViewRequest::PlanePicked(plane) => Some(plane.clone()),
                            _ => None,
                        })
                        .pop()
                })
                .flatten()
            {
                let plane = match picked {
                    PlaneCandidate::World(plane) => SectionPlane::World(plane),
                    PlaneCandidate::Datum(id) => SectionPlane::Datum(id),
                    PlaneCandidate::Face(face) => SectionPlane::Face(face.name),
                };
                self.set_section_plane(cx.viewport, plane);
            }
        }
        let changes = std::mem::take(&mut self.section_changes);
        if !changes.is_empty() {
            if let Some(data) = cx.view.open_data_by_id::<M>(cx.data) {
                let mut cb = project::ChangeBuilder::from(&data);
                for change in changes {
                    data.apply_persistent_user(M::section_change(change), &mut cb);
                }
                cx.commit_user_state(cb);
            }
        }
        let stored = cx
            .view
            .open_data_by_id::<M>(cx.data)
            .map_or_default(|data| M::sections(data.persistent_user).to_vec());
        if let Some(panel) = self.section.as_mut().filter(|s| s.centering) {
            let model = built(cx.view, cx.data);
            panel.centering = false;
            panel.offset = panel
                .plane
                .as_ref()
                .zip(model.as_deref())
                .and_then(|(plane, model)| plane.center_offset(model))
                .unwrap_or(0.0);
            panel.offset_input =
                crate::ui::numbers::value_text(units, Unit::Millimeter, panel.offset);
        }
        let model = stored
            .iter()
            .map(|s| &s.plane)
            .chain(self.section.as_ref().and_then(|s| s.plane.as_ref()))
            .any(|plane| !matches!(plane, SectionPlane::World(_)))
            .then(|| shown(cx.view, cx.data))
            .flatten();
        let drafted = self.section.as_ref().and_then(SectionPanel::section);
        self.sections_lost = model.map_or_else(Vec::new, |model| {
            stored
                .iter()
                .chain(&drafted)
                .filter(|s| match &s.plane {
                    SectionPlane::World(_) => false,
                    SectionPlane::Datum(id) => !model.datum_frames.iter().any(|(d, _)| d == id),
                    SectionPlane::Face(name) => {
                        model.names.beside(name).resolve_or_twins(name).is_empty()
                    }
                })
                .map(|s| s.id)
                .collect()
        });
        let mut shown = self.cutting_sections(&stored);
        self.sections_uncut = shown
            .split_off(shown.len().min(MAX_CLIP_PLANES))
            .into_iter()
            .map(|s| s.id)
            .collect();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.sections = shown);
    }

    /// The open Section Analysis panel, naming its plane with `plane_label`
    /// and editing its offset with `offset`, its messages sent through `wrap`.
    pub fn section_dialog<'a, M: Clone + 'a>(
        &'a self,
        plane_label: impl Fn(&SectionPlane) -> String,
        offset: iced::Element<'a, M>,
        wrap: impl Fn(AnalysisMessage) -> M,
    ) -> Option<icara::Dialog<'a, M>> {
        use iced::widget::{column, row};
        let panel = self.section.as_ref()?;
        let message = |m| wrap(AnalysisMessage::Section(m));
        let mut body = column![].spacing(8);
        let pick = message(SectionMessage::PickPlane);
        body = body.push(
            icara::selection_field(
                "Plane",
                panel
                    .plane
                    .as_ref()
                    .filter(|_| !panel.picking)
                    .map(plane_label),
                "Pick a plane or flat face",
            )
            .active(panel.picking)
            .on_activate(pick.clone())
            .on_clear(pick)
            .error(
                (!panel.picking && self.sections_lost.contains(&panel.id))
                    .then_some("This plane is no longer in the model."),
            ),
        );
        let origin = |label, plane| {
            icara::segment_button(
                label,
                panel.plane == Some(SectionPlane::World(plane)),
                Some(message(SectionMessage::OnPlane(plane))),
            )
        };
        body = body.push(icara::caption(
            "Origin plane",
            row![
                origin("XY", Plane::XY),
                origin("XZ", Plane::XZ),
                origin("YZ", Plane::YZ),
            ],
        ));
        body = body.push(offset);
        body = body.push(row![icara::segment_button(
            "Flip",
            panel.flip,
            Some(message(SectionMessage::ToggleFlip))
        )]);
        // The prompt sits above the footer and keeps its line once a plane is picked, so picking moves no row.
        let prompt = icara::prompt_line(
            if panel.picking {
                "Pick a plane or a flat face in the view."
            } else {
                " "
            },
            false,
        );
        Some(
            icara::Dialog::new(panel.name.clone(), body)
                .hint(Some(prompt))
                .actions(
                    ("Cancel", Some(message(SectionMessage::Cancel))),
                    (
                        "Accept",
                        panel
                            .plane
                            .is_some()
                            .then(|| message(SectionMessage::Close)),
                    ),
                ),
        )
    }

    /// One row per saved section with its eye, `None` while there are none.
    /// Rows only open their menu and the panel while `locked` is false.
    #[must_use]
    pub fn section_rows<'a>(
        &'a self,
        sections: &'a [SectionView],
        locked: bool,
    ) -> Option<iced::Element<'a, AnalysisMessage>> {
        if sections.is_empty() {
            return None;
        }
        let message = AnalysisMessage::Section;
        let rows = sections.iter().map(|section| {
            let id = section.id;
            let editing = self.section.as_ref().is_some_and(|s| s.id == id);
            let uncut = self.sections_uncut.contains(&id);
            let mut row = icara::tree_row(
                icara::RowIcon::Icon(icara::Icon::Section),
                section.name.clone(),
            )
            .trailing(Some(icara::eye_toggle(
                !section.shown,
                (!editing).then_some(message(SectionMessage::ToggleShown(id))),
            )))
            .error(self.sections_lost.contains(&id))
            .warning(uncut)
            .selected(editing);
            if !locked {
                row = row
                    .on_press(message(SectionMessage::CloseMenu))
                    .on_double_click(message(SectionMessage::Edit(id)))
                    .on_right_press(move |at| message(SectionMessage::OpenMenu(id, at)))
                    .on_key(move |key| match key.as_ref() {
                        Key::Named(Named::Delete | Named::Backspace) => {
                            Some(message(SectionMessage::Remove(id)))
                        }
                        Key::Character("h") => Some(message(SectionMessage::ToggleShown(id))),
                        _ => None,
                    });
            }
            if uncut {
                icara::tooltip(row, "Only six sections cut at once")
            } else {
                row.into()
            }
        });
        Some(iced::widget::column(rows).into())
    }

    /// The Sections panel of `section_rows`, `None` while there are none.
    pub fn sections_panel<'a, M: Clone + 'a>(
        &'a self,
        sections: &'a [SectionView],
        locked: bool,
        collapsed: bool,
        on_toggle: M,
        map: impl Fn(AnalysisMessage) -> M + 'a,
    ) -> Option<iced::Element<'a, M>> {
        let rows = self.section_rows(sections, locked)?;
        let body = iced::widget::scrollable(iced::widget::container(rows.map(map)).padding(
            iced::Padding {
                left: icara::timeline::GUTTER,
                ..iced::Padding::ZERO
            },
        ));
        Some(
            icara::collapsible_panel("Sections", collapsed, on_toggle, None, body)
                .style(icara::theme::panel_translucent_style)
                .width(iced::Length::Fill)
                .into(),
        )
    }

    /// The open section row menu, kept inside `window`.
    #[must_use]
    pub fn section_menu<'a>(
        &'a self,
        sections: &[SectionView],
        window: iced::Rectangle,
    ) -> Option<iced::Element<'a, AnalysisMessage>> {
        let (id, position) = self.section_menu?;
        let section = sections.iter().find(|s| s.id == id)?;
        let message = |m| Some(AnalysisMessage::Section(m));
        let items = [
            icara::menu_item("Edit", message(SectionMessage::Edit(id))),
            icara::menu_item(
                if section.shown { "Hide" } else { "Show" },
                message(SectionMessage::ToggleShown(id)),
            ),
            icara::menu_separator(),
            icara::menu_item("Delete", message(SectionMessage::Remove(id))),
        ];
        let height = icara::menu::menu_height(&items);
        let position = iced::Point::new(
            position
                .x
                .clamp(0.0, (window.width - icara::menu::MENU_WIDTH).max(0.0)),
            position.y.clamp(0.0, (window.height - height).max(0.0)),
        );
        Some(icara::context_menu(
            position,
            &items,
            None,
            |_| AnalysisMessage::Section(SectionMessage::HoverMenu),
            AnalysisMessage::Section(SectionMessage::CloseMenu),
        ))
    }
}

fn set_plane_picking(viewport: &viewport::Viewport, picking: bool) {
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            s.inbox.pick_mode = if picking {
                PickMode::Plane
            } else {
                PickMode::Normal
            };
            s.view.plane_hover = None;
            s.outbox
                .withdraw(|r| matches!(r, ViewRequest::PlanePicked(_)));
            s.view.hovered = None;
            s.view.selected = Shared::default();
            s.view.selected_datums.clear();
        });
}

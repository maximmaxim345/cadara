//! The Section Analysis panel: cuts the view of the model with a plane, leaving the model unchanged.

use crate::part::{Message, PartWorkspace, ViewCx};

use crate::part::numbers::Field;

use glam::Vec3;
use modeling_module::operation::sketch::Plane;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::section::Section;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};

/// The section of this viewer, kept after its panel closes until removed.
#[derive(Debug, Clone, PartialEq)]
pub struct SectionPanel {
    /// The Section Analysis panel is open.
    pub shown: bool,
    plane: Option<PlaneCandidate>,
    /// Clicks in the view pick the plane.
    pub picking: bool,
    pub(crate) offset_input: String,
    /// Last valid offset in millimeters, kept while the field holds a typo.
    offset: f64,
    /// The camera position when the plane was set.
    eye: Vec3,
    flip: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum SectionMessage {
    /// The toolbar button: opens the panel, or closes it when open.
    Toggle,
    /// Opens the panel cutting along an origin plane.
    OnPlane(Plane),
    PickPlane,
    ToggleFlip,
    /// Closes the panel, keeping a section that has its plane.
    Close,
    /// Turns the section off.
    Remove,
}

impl PartWorkspace {
    /// Whether the Section Analysis panel is open.
    pub(crate) fn section_shown(&self) -> bool {
        self.section.as_ref().is_some_and(|s| s.shown)
    }

    pub(crate) fn update_section(&mut self, cx: &ViewCx<'_>, message: SectionMessage) {
        match message {
            SectionMessage::Toggle if self.section_shown() => {
                self.hide_section_panel(cx);
            }
            SectionMessage::Toggle => self.open_section(cx),
            SectionMessage::OnPlane(plane) => {
                if !self.section_shown() {
                    self.open_section(cx);
                }
                self.set_section_plane(cx, PlaneCandidate::World(plane));
            }
            SectionMessage::PickPlane => {
                let Some(panel) = &mut self.section else {
                    return;
                };
                if panel.picking && panel.plane.is_some() {
                    panel.picking = false;
                    Self::set_plane_picking(cx, false);
                } else {
                    panel.picking = true;
                    Self::set_plane_picking(cx, true);
                }
            }
            SectionMessage::ToggleFlip => {
                if let Some(panel) = &mut self.section {
                    panel.flip = !panel.flip;
                }
            }
            SectionMessage::Close => self.hide_section_panel(cx),
            SectionMessage::Remove => self.close_section(cx),
        }
    }

    /// Shows the section offset in the document units.
    pub(crate) fn sync_section_offset(&mut self, cx: &ViewCx<'_>) {
        let Some(offset) = self.section.as_ref().map(|p| p.offset) else {
            return;
        };
        let text = Self::value_text(cx, crate::part::numbers::Unit::Millimeter, offset);
        if let Some(panel) = &mut self.section {
            panel.offset_input = text;
        }
    }

    pub(crate) fn set_section_offset(&mut self, cx: &ViewCx<'_>, text: String) {
        let offset = self.parse_field(cx, Field::SectionOffset, &text);
        if let Some(panel) = &mut self.section {
            if let Some(offset) = offset {
                panel.offset = offset;
            }
            panel.offset_input = text;
        }
    }

    /// Opens the panel on the current section, or on a new one picking its plane.
    fn open_section(&mut self, cx: &ViewCx<'_>) {
        if Self::draft(cx).is_some() {
            return;
        }
        self.selected_step = None;
        if let Some(panel) = &mut self.section {
            panel.shown = true;
            return;
        }
        self.section = Some(SectionPanel {
            shown: true,
            plane: None,
            picking: true,
            offset_input: "0".into(),
            offset: 0.0,
            eye: Vec3::ZERO,
            flip: false,
        });
        Self::set_plane_picking(cx, true);
    }

    /// Closes the panel, and the section too while it has no plane yet.
    pub(crate) fn hide_section_panel(&mut self, cx: &ViewCx<'_>) {
        let Some(panel) = &mut self.section else {
            return;
        };
        if panel.plane.is_none() {
            self.close_section(cx);
            return;
        }
        panel.shown = false;
        if std::mem::take(&mut panel.picking) {
            Self::set_plane_picking(cx, false);
        }
    }

    pub(crate) fn close_section(&mut self, cx: &ViewCx<'_>) {
        if self.section.take().is_some() {
            Self::set_plane_picking(cx, false);
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.section = None);
        }
    }

    fn set_section_plane(&mut self, cx: &ViewCx<'_>, plane: PlaneCandidate) {
        let eye = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.camera.pos);
        if let (Some(panel), Some(eye)) = (&mut self.section, eye) {
            panel.plane = Some(plane);
            panel.eye = eye;
            panel.flip = false;
            panel.picking = false;
            Self::set_plane_picking(cx, false);
        }
    }

    fn set_plane_picking(cx: &ViewCx<'_>, picking: bool) {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = if picking {
                    PickMode::Plane
                } else {
                    PickMode::Normal
                };
                s.plane_hover = None;
                s.plane_picked = None;
                s.hovered = None;
                s.selected.clear();
            });
    }

    /// Passes on the sketch slice, takes a plane clicked in the view and
    /// shows the cut, closing the panel when a step dialog or sketch takes over.
    pub(crate) fn sync_section(&mut self, cx: &ViewCx<'_>) {
        let slice = cx.shared.sketch_slice;
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.sketch_slice = slice);
        let Some(panel) = &self.section else {
            return;
        };
        if panel.shown
            && (self.selected_step.is_some() || Self::session(cx).active_sketch.is_some())
        {
            self.hide_section_panel(cx);
        }
        let Some(panel) = &self.section else {
            return;
        };
        if panel.picking {
            if let Some(picked) = cx
                .viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.plane_picked.take())
                .flatten()
            {
                self.set_section_plane(cx, picked);
            }
        }
        let section = self.section.as_ref().and_then(|panel| {
            Some(Section {
                plane: panel.plane.clone()?,
                offset: panel.offset,
                eye: panel.eye,
                flip: panel.flip,
            })
        });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.section = section);
    }

    pub(crate) fn section_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        use iced::widget::{column, row};
        let panel = self.section.as_ref().filter(|s| s.shown)?;
        let mut body = column![].spacing(8);
        if panel.picking {
            body = body.push(icara::prompt_line(
                "Pick a plane or a flat face in the view.",
                false,
            ));
        }
        let pick = Message::Section(SectionMessage::PickPlane);
        body = body.push(
            icara::selection_field(
                "Plane",
                panel
                    .plane
                    .as_ref()
                    .filter(|_| !panel.picking)
                    .map(|plane| Self::plane_candidate_label(cx, plane)),
                "Pick a plane or flat face",
            )
            .active(panel.picking)
            .on_activate(pick.clone())
            .on_clear(pick)
            .error(
                cx.viewport
                    .state
                    .plugin_state::<ModelingViewportState>()
                    .is_some_and(|s| s.section_lost && !panel.picking)
                    .then_some("This plane is no longer in the model."),
            ),
        );
        body = body.push(self.number_field(
            cx,
            Field::SectionOffset,
            "Offset",
            &panel.offset_input,
            None,
            None,
        ));
        body = body.push(row![icara::segment_button(
            "Flip",
            panel.flip,
            Some(Message::Section(SectionMessage::ToggleFlip))
        )]);
        body = body.push(icara::dialog_footer(
            ("Cancel", Some(Message::Section(SectionMessage::Remove))),
            ("OK", Some(Message::Section(SectionMessage::Close))),
        ));
        Some(
            icara::panel("Section Analysis", body)
                .style(icara::theme::panel_translucent_style)
                .width(crate::part::design_panel::DIALOG_WIDTH)
                .into(),
        )
    }

    /// A chip naming the section while its panel is closed, to edit or remove it.
    pub(crate) fn section_chip<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        use iced::widget::{row, text};
        self.section.as_ref().filter(|s| !s.shown)?;
        Some(
            icara::toolbar_group(
                row![
                    text("\u{25e9} Section").size(icara::theme::TEXT_BODY),
                    icara::link_button(
                        "Edit",
                        Self::draft(cx)
                            .is_none()
                            .then_some(Message::Section(SectionMessage::Toggle))
                    ),
                    icara::tooltip(
                        icara::icon_button(
                            "\u{2715}",
                            Some(Message::Section(SectionMessage::Remove))
                        ),
                        "Turn the section off"
                    ),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center),
            )
            .padding([2, 8])
            .into(),
        )
    }
}

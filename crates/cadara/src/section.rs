//! The Section Analysis panel: cuts the view of the model with a plane, leaving the model unchanged.

use crate::{App, Message};
use glam::Vec3;
use modeling_module::operation::sketch::Plane;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::section::Section;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};

/// What the open panel cuts with.
#[derive(Debug, Clone, PartialEq)]
pub struct SectionPanel {
    plane: Option<PlaneCandidate>,
    /// Clicks in the view pick the plane.
    pub picking: bool,
    offset_input: String,
    /// Last valid offset in millimeters, kept while the field holds a typo.
    offset: f64,
    /// The camera position when the plane was set.
    eye: Vec3,
    flip: bool,
}

#[derive(Debug, Clone)]
pub enum SectionMessage {
    /// The toolbar button: opens the panel, or closes it when open.
    Toggle,
    /// Opens the panel cutting along an origin plane.
    OnPlane(Plane),
    PickPlane,
    OffsetInput(String),
    ToggleFlip,
    Close,
}

impl App {
    pub(crate) fn update_section(&mut self, message: SectionMessage) {
        match message {
            SectionMessage::Toggle if self.section.is_some() => self.close_section(),
            SectionMessage::Toggle => self.open_section(),
            SectionMessage::OnPlane(plane) => {
                if self.section.is_none() {
                    self.open_section();
                }
                self.set_section_plane(PlaneCandidate::World(plane));
            }
            SectionMessage::PickPlane => {
                let Some(panel) = &mut self.section else {
                    return;
                };
                if panel.picking && panel.plane.is_some() {
                    panel.picking = false;
                    self.set_plane_picking(false);
                } else {
                    panel.picking = true;
                    self.set_plane_picking(true);
                }
            }
            SectionMessage::OffsetInput(text) => {
                if let Some(panel) = &mut self.section {
                    if let Some(offset) = crate::dialogs::parse_length(&text) {
                        panel.offset = offset;
                    }
                    panel.offset_input = text;
                }
            }
            SectionMessage::ToggleFlip => {
                if let Some(panel) = &mut self.section {
                    panel.flip = !panel.flip;
                }
            }
            SectionMessage::Close => self.close_section(),
        }
    }

    fn open_section(&mut self) {
        if self.draft().is_some() {
            return;
        }
        self.selected_step = None;
        self.section = Some(SectionPanel {
            plane: None,
            picking: true,
            offset_input: "0".into(),
            offset: 0.0,
            eye: Vec3::ZERO,
            flip: false,
        });
        self.set_plane_picking(true);
    }

    pub(crate) fn close_section(&mut self) {
        if self.section.take().is_some() {
            self.set_plane_picking(false);
            self.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.section = None);
        }
    }

    fn set_section_plane(&mut self, plane: PlaneCandidate) {
        let eye = self
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.camera.pos);
        if let (Some(panel), Some(eye)) = (&mut self.section, eye) {
            panel.plane = Some(plane);
            panel.eye = eye;
            panel.flip = false;
            panel.picking = false;
            self.set_plane_picking(false);
        }
    }

    fn set_plane_picking(&self, picking: bool) {
        self.viewport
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

    /// Takes a plane clicked in the view and shows the panel's cut, closing
    /// the panel when a step dialog or sketch takes over.
    pub(crate) fn sync_section(&mut self) {
        let Some(panel) = &self.section else {
            return;
        };
        if self.selected_step.is_some() || self.session().active_sketch.is_some() {
            self.close_section();
            return;
        }
        if panel.picking {
            if let Some(picked) = self
                .viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.plane_picked.take())
                .flatten()
            {
                self.set_section_plane(picked);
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
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.section = section);
    }

    pub(crate) fn section_dialog(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{column, row};
        let panel = self.section.as_ref()?;
        let mut body = column![].spacing(8);
        if panel.picking {
            body = body.push(icara::prompt_line(
                "Pick a plane or a flat face in the view.",
                false,
            ));
        }
        let pick = Message::Section(SectionMessage::PickPlane);
        body = body.push(icara::selection_field(
            "Plane",
            panel
                .plane
                .as_ref()
                .filter(|_| !panel.picking)
                .map(|plane| self.plane_candidate_label(plane)),
            "Pick a plane or flat face",
            panel.picking,
            pick.clone(),
            pick,
            self.viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .is_some_and(|s| s.section_lost && !panel.picking)
                .then_some("This plane is no longer in the model."),
        ));
        body = body.push(
            icara::value_field("Offset", &panel.offset_input, "mm")
                .error(
                    crate::dialogs::parse_length(&panel.offset_input)
                        .is_none()
                        .then_some("Enter a length, like 5 or 5 mm."),
                )
                .on_input(|text| Message::Section(SectionMessage::OffsetInput(text))),
        );
        body = body.push(row![icara::segment_button(
            "Flip",
            panel.flip,
            Some(Message::Section(SectionMessage::ToggleFlip))
        )]);
        let close = Some(Message::Section(SectionMessage::Close));
        body = body.push(icara::dialog_footer(
            ("Cancel", close.clone()),
            ("OK", close),
        ));
        Some(
            icara::dialog("Section Analysis", body)
                .style(icara::theme::panel_translucent_style)
                .width(icara::DIALOG_WIDTH)
                .into(),
        )
    }
}

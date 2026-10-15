//! The Section Analysis panel: cuts the view of the model with a plane, leaving the model unchanged.

use crate::analysis::{Analysis, AnalysisMessage};

use glam::Vec3;
use modeling_module::expression::Units;
use modeling_module::number::Unit;
use modeling_module::operation::sketch::Plane;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::section::Section;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};

/// The section of this viewer, kept after its panel closes until removed.
#[derive(Debug, Clone, PartialEq)]
pub struct SectionPanel {
    /// The Section Analysis panel is open.
    pub shown: bool,
    pub plane: Option<PlaneCandidate>,
    /// Clicks in the view pick the plane.
    pub picking: bool,
    pub offset_input: String,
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

impl Analysis {
    /// Whether the Section Analysis panel is open.
    pub fn section_shown(&self) -> bool {
        self.section.as_ref().is_some_and(|s| s.shown)
    }

    /// Whether clicks in the view pick the section's plane.
    pub fn section_picking(&self) -> bool {
        self.section.as_ref().is_some_and(|s| s.picking)
    }

    /// Whether a section cuts the view or its panel is open.
    pub const fn has_section(&self) -> bool {
        self.section.is_some()
    }

    /// The typed offset, for edits that rename what it refers to.
    pub fn section_offset_input_mut(&mut self) -> Option<&mut String> {
        self.section.as_mut().map(|s| &mut s.offset_input)
    }

    pub(crate) fn update_section(
        &mut self,
        viewport: &viewport::Viewport,
        message: SectionMessage,
    ) {
        match message {
            SectionMessage::Toggle if self.section_shown() => {
                self.hide_section_panel(viewport);
            }
            SectionMessage::Toggle => self.open_section(viewport),
            SectionMessage::OnPlane(plane) => {
                if !self.section_shown() {
                    self.open_section(viewport);
                }
                self.set_section_plane(viewport, PlaneCandidate::World(plane));
            }
            SectionMessage::PickPlane => {
                let Some(panel) = &mut self.section else {
                    return;
                };
                if panel.picking && panel.plane.is_some() {
                    panel.picking = false;
                    set_plane_picking(viewport, false);
                } else {
                    panel.picking = true;
                    set_plane_picking(viewport, true);
                }
            }
            SectionMessage::ToggleFlip => {
                if let Some(panel) = &mut self.section {
                    panel.flip = !panel.flip;
                }
            }
            SectionMessage::Close => self.hide_section_panel(viewport),
            SectionMessage::Remove => self.close_section(viewport),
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
    pub fn section_offset_input(&self) -> Option<&str> {
        self.section.as_ref().map(|s| s.offset_input.as_str())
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

    /// Opens the panel on the current section, or on a new one picking its plane.
    fn open_section(&mut self, viewport: &viewport::Viewport) {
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
        set_plane_picking(viewport, true);
    }

    /// Closes the panel, and the section too while it has no plane yet.
    pub fn hide_section_panel(&mut self, viewport: &viewport::Viewport) {
        let Some(panel) = &mut self.section else {
            return;
        };
        if panel.plane.is_none() {
            self.close_section(viewport);
            return;
        }
        panel.shown = false;
        if std::mem::take(&mut panel.picking) {
            set_plane_picking(viewport, false);
        }
    }

    pub fn close_section(&mut self, viewport: &viewport::Viewport) {
        if self.section.take().is_some() {
            set_plane_picking(viewport, false);
            viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.section = None);
        }
    }

    fn set_section_plane(&mut self, viewport: &viewport::Viewport, plane: PlaneCandidate) {
        let eye = viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.camera.pos);
        if let (Some(panel), Some(eye)) = (&mut self.section, eye) {
            panel.plane = Some(plane);
            panel.eye = eye;
            panel.flip = false;
            panel.picking = false;
            set_plane_picking(viewport, false);
        }
    }

    /// Takes a plane clicked in the view and shows the cut, closing the panel while `covered`.
    pub fn sync_section(&mut self, viewport: &viewport::Viewport, covered: bool) {
        let Some(panel) = &self.section else {
            return;
        };
        if panel.shown && covered {
            self.hide_section_panel(viewport);
        }
        let Some(panel) = &self.section else {
            return;
        };
        if panel.picking {
            if let Some(picked) = viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.plane_picked.take())
                .flatten()
            {
                self.set_section_plane(viewport, picked);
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
        viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.section = section);
    }

    /// The open Section Analysis panel, naming its plane with `plane_label`
    /// and editing its offset with `offset`, its messages sent through `wrap`.
    pub fn section_dialog<'a, M: Clone + 'a>(
        &'a self,
        viewport: &viewport::Viewport,
        plane_label: impl Fn(&PlaneCandidate) -> String,
        offset: iced::Element<'a, M>,
        wrap: impl Fn(AnalysisMessage) -> M,
    ) -> Option<iced::Element<'a, M>> {
        use iced::widget::{column, row};
        let panel = self.section.as_ref().filter(|s| s.shown)?;
        let message = |m| wrap(AnalysisMessage::Section(m));
        let mut body = column![].spacing(8);
        if panel.picking {
            body = body.push(icara::prompt_line(
                "Pick a plane or a flat face in the view.",
                false,
            ));
        }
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
                viewport
                    .state
                    .plugin_state::<ModelingViewportState>()
                    .is_some_and(|s| s.section_lost && !panel.picking)
                    .then_some("This plane is no longer in the model."),
            ),
        );
        body = body.push(offset);
        body = body.push(row![icara::segment_button(
            "Flip",
            panel.flip,
            Some(message(SectionMessage::ToggleFlip))
        )]);
        body = body.push(icara::dialog_footer(
            ("Cancel", Some(message(SectionMessage::Remove))),
            ("OK", Some(message(SectionMessage::Close))),
        ));
        Some(
            icara::panel("Section Analysis", body)
                .style(icara::theme::panel_translucent_style)
                .width(crate::DIALOG_WIDTH)
                .into(),
        )
    }

    /// A chip naming the section while its panel is closed, to edit it unless `locked`, or remove it.
    pub fn section_chip(&self, locked: bool) -> Option<iced::Element<'_, AnalysisMessage>> {
        use iced::widget::{row, text};
        self.section.as_ref().filter(|s| !s.shown)?;
        let message = |m| AnalysisMessage::Section(m);
        Some(
            icara::toolbar_group(
                row![
                    text("\u{25e9} Section").size(icara::theme::TEXT_BODY),
                    icara::link_button(
                        "Edit",
                        (!locked).then_some(message(SectionMessage::Toggle))
                    ),
                    icara::tooltip(
                        icara::icon_button("\u{2715}", Some(message(SectionMessage::Remove))),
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

fn set_plane_picking(viewport: &viewport::Viewport, picking: bool) {
    viewport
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

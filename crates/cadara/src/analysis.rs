//! The analysis tools and view controls every workspace showing a built model offers:
//! Section, Measure, and the home view, fit and projection buttons under the view cube.

mod measure;
mod section;

pub use section::SectionMessage;

use modeling_workspace::viewport::camera::StandardView;
use modeling_workspace::viewport::navigation::view_cube::{VIEW_CUBE_MARGIN, VIEW_CUBE_SIZE};
use modeling_workspace::viewport::state::ModelingViewportState;

/// The Section and Measure tools of one tab.
#[derive(Debug, Clone, Default)]
pub struct Analysis {
    section: Option<section::SectionPanel>,
    measure: Option<measure::MeasureTool>,
}

#[derive(Debug, Clone, Copy)]
pub enum AnalysisMessage {
    Section(SectionMessage),
    /// Opens or closes the Measure panel.
    ToggleMeasure,
    FitView,
    /// Looks straight onto the active sketch's plane.
    LookAt,
    SetView(StandardView),
    ToggleProjection,
}

impl Analysis {
    pub fn update(&mut self, viewport: &viewport::Viewport, message: AnalysisMessage) {
        let state = |change: fn(&mut ModelingViewportState)| {
            viewport.state.with_plugin_state_mut(change);
        };
        match message {
            AnalysisMessage::Section(message) => self.update_section(viewport, message),
            AnalysisMessage::ToggleMeasure => self.toggle_measure(viewport),
            AnalysisMessage::FitView => state(ModelingViewportState::fit_all),
            AnalysisMessage::LookAt => state(ModelingViewportState::look_at_sketch),
            AnalysisMessage::ToggleProjection => state(ModelingViewportState::toggle_projection),
            AnalysisMessage::SetView(view) => {
                viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.orient(view.yaw_pitch());
                    });
            }
        }
    }

    /// Whether `message` opens the Section or Measure panel.
    pub fn opens(&self, message: AnalysisMessage) -> bool {
        match message {
            AnalysisMessage::Section(SectionMessage::Toggle | SectionMessage::OnPlane(_)) => {
                !self.section_shown()
            }
            AnalysisMessage::ToggleMeasure => !self.measuring(),
            _ => false,
        }
    }

    /// The Inspect group's tools, greyed while `locked`.
    pub fn tools(&self, locked: bool) -> Vec<icara::Tool<AnalysisMessage>> {
        vec![
            icara::Tool::new(
                "\u{25e9}",
                "Section",
                self.has_section(),
                (!locked).then_some(AnalysisMessage::Section(SectionMessage::Toggle)),
            ),
            icara::Tool::new(
                "\u{21a6}",
                "Measure",
                self.measuring(),
                (!locked).then_some(AnalysisMessage::ToggleMeasure),
            ),
        ]
    }

    /// Home view, fit and projection buttons centered under the view cube, above the section chip.
    /// While `sketching`, the view keeps its projection and offers Look at in place of home.
    /// The chip's Edit is greyed while `locked`.
    pub fn view_controls<'a>(
        &'a self,
        viewport: &viewport::Viewport,
        sketching: bool,
        locked: bool,
    ) -> iced::Element<'a, AnalysisMessage> {
        use icara::Icon;
        let button = |icon, tip, message| {
            icara::tooltip(icara::icon_toggle(icon, false, Some(message)), tip)
        };
        let fit = button(Icon::Fit, "Fit (F)", AnalysisMessage::FitView);
        let buttons = if sketching {
            iced::widget::row![
                button(Icon::LookAt, "Look at", AnalysisMessage::LookAt),
                fit
            ]
        } else {
            let orthographic = viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.orthographic)
                .unwrap_or_default();
            let (icon, tip) = if orthographic {
                (Icon::Orthographic, "Orthographic (O)")
            } else {
                (Icon::Perspective, "Perspective (O)")
            };
            iced::widget::row![
                button(
                    Icon::Home,
                    "Home view",
                    AnalysisMessage::SetView(StandardView::Iso)
                ),
                fit,
                button(icon, tip, AnalysisMessage::ToggleProjection),
            ]
        }
        .spacing(2);
        let controls = iced::widget::column![
            icara::shield(icara::toolbar_group(buttons)),
            self.section_chip(locked).map(icara::shield),
        ]
        .spacing(6)
        .align_x(iced::Alignment::Center);
        let group = iced::widget::container(controls).center_x(VIEW_CUBE_SIZE);
        iced::widget::container(group)
            .width(iced::Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .padding(iced::Padding {
                top: crate::PANEL_TOP + VIEW_CUBE_SIZE + 4.0,
                right: VIEW_CUBE_MARGIN,
                bottom: 0.0,
                left: 0.0,
            })
            .into()
    }
}

/// The analysis message of a key press no widget captured: V, U and O.
pub fn shortcut(
    key: &iced::keyboard::Key,
    modifiers: iced::keyboard::Modifiers,
) -> Option<AnalysisMessage> {
    use iced::keyboard::Key;
    let plain =
        !modifiers.command() && !modifiers.control() && !modifiers.alt() && !modifiers.shift();
    match key.as_ref() {
        Key::Character("v") if plain => Some(AnalysisMessage::Section(SectionMessage::Toggle)),
        Key::Character("u") if plain => Some(AnalysisMessage::ToggleMeasure),
        Key::Character("o") if plain => Some(AnalysisMessage::ToggleProjection),
        _ => None,
    }
}

/// The analysis message a debug driver message names, shared by every workspace.
#[cfg(not(target_arch = "wasm32"))]
pub fn debug_message(name: &str, arg: &str) -> Option<AnalysisMessage> {
    use modeling_module::operation::sketch::Plane;
    Some(match name {
        "measure" => AnalysisMessage::ToggleMeasure,
        "fit" => AnalysisMessage::FitView,
        "projection" => AnalysisMessage::ToggleProjection,
        "lookat" => AnalysisMessage::LookAt,
        "view" => AnalysisMessage::SetView(match arg {
            "front" => StandardView::Front,
            "back" => StandardView::Back,
            "top" => StandardView::Top,
            "bottom" => StandardView::Bottom,
            "left" => StandardView::Left,
            "right" => StandardView::Right,
            "iso" => StandardView::Iso,
            _ => return None,
        }),
        "section" => AnalysisMessage::Section(match arg {
            "" => SectionMessage::Toggle,
            "pick" => SectionMessage::PickPlane,
            "off" => SectionMessage::Remove,
            "xy" => SectionMessage::OnPlane(Plane::XY),
            "yz" => SectionMessage::OnPlane(Plane::YZ),
            "xz" => SectionMessage::OnPlane(Plane::XZ),
            _ => return None,
        }),
        _ => return None,
    })
}

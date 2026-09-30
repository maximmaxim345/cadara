//! The Measure tool: pick one or two faces, edges or snap points and read
//! their sizes, distance and angle.

use crate::numbers::format_value;
use crate::{App, Message};
use modeling_module::topo::name::SubshapeKind;
use modeling_module::topo::registry::NameRegistry;
use modeling_module::ModelingModule;
use modeling_workspace::measure::{Measurement, Quantity, Target};
use modeling_workspace::viewport::state::{
    ModelingViewportState, PickMode, SelectedPick, SnapPick,
};
use occara::shape::Shape;

/// One pick of the Measure tool, in the order they were made.
#[derive(Debug, Clone, PartialEq)]
enum Pick {
    Entity(SelectedPick),
    Point(SnapPick),
}

/// The open Measure panel.
#[derive(Debug, Clone, Default)]
pub struct MeasureTool {
    picks: Vec<Pick>,
    measurement: Measurement,
    /// The project view `measurement` was taken in, so edits and undo measure again.
    measured: Option<std::sync::Arc<project::ProjectView>>,
}

impl App {
    /// Opens the Measure panel, or closes it when it is open.
    pub(crate) fn toggle_measure(&mut self) {
        if self.measure.is_some() {
            self.close_measure();
            return;
        }
        if self.draft().is_some() || self.session().active_sketch.is_some() {
            return;
        }
        self.selected_step = None;
        self.pending_step = None;
        self.close_section();
        self.release_fields();
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = PickMode::Measure;
            });
        self.measure = Some(MeasureTool::default());
    }

    pub(crate) fn close_measure(&mut self) {
        if self.measure.take().is_some() {
            self.release_fields();
        }
    }

    /// Esc drops the picks, then closes the panel.
    pub(crate) fn escape_measure(&mut self) {
        let has_picks = self.measure.as_ref().is_some_and(|m| !m.picks.is_empty());
        if has_picks {
            self.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.selected.clear();
                    s.picked_snaps.clear();
                });
        } else {
            self.close_measure();
        }
    }

    /// Follows the viewport picks, keeping the two newest, and measures them when they change.
    pub(crate) fn sync_measure(&mut self) {
        let Some(tool) = &self.measure else {
            return;
        };
        let Some(state) = self.viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        // Another tool took over the viewport picks.
        if state.pick_mode != PickMode::Measure {
            self.measure = None;
            return;
        }
        let current: Vec<Pick> = state
            .selected
            .iter()
            .cloned()
            .map(Pick::Entity)
            .chain(state.picked_snaps.iter().cloned().map(Pick::Point))
            .collect();
        let mut picks: Vec<Pick> = tool
            .picks
            .iter()
            .filter(|p| current.contains(p))
            .cloned()
            .collect();
        picks.extend(current.into_iter().filter(|p| !tool.picks.contains(p)));
        if picks.len() > 2 {
            let dropped: Vec<Pick> = picks.drain(..picks.len() - 2).collect();
            self.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    for pick in &dropped {
                        match pick {
                            Pick::Entity(entity) => {
                                s.selected.remove(entity);
                            }
                            Pick::Point(point) => s.picked_snaps.retain(|p| p != point),
                        }
                    }
                });
        }
        let current_view = tool
            .measured
            .as_ref()
            .is_some_and(|v| std::sync::Arc::ptr_eq(v, &self.project_view));
        if picks == tool.picks && current_view {
            return;
        }
        let measurement = self.measure_picks(&picks);
        self.measure = Some(MeasureTool {
            picks,
            measurement,
            measured: Some(std::sync::Arc::clone(&self.project_view)),
        });
    }

    fn measure_picks(&self, picks: &[Pick]) -> Measurement {
        let Some(data) = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.data_uuid)
        else {
            return Measurement::default();
        };
        let built = data.persistent.build_session_with(
            data.session_data,
            &modeling_workspace::inserts::ProjectInserts::of_view(
                &self.project_view,
                self.document_id,
            ),
        );
        let is_pick = |sub: &Shape, pick: &SelectedPick| {
            built.names.name_of(sub) == Some(&pick.name)
                && NameRegistry::fingerprint(sub) == pick.fingerprint
        };
        let targets: Option<Vec<Target>> = picks
            .iter()
            .map(|pick| match pick {
                Pick::Point(snap) => Some(Target::Point(snap.point.at.as_dvec3().into())),
                Pick::Entity(entity) if entity.kind == SubshapeKind::Face => built
                    .shape
                    .faces()
                    .find(|f| is_pick(&Shape::from_face(f), entity))
                    .map(Target::Face),
                Pick::Entity(entity) => built
                    .shape
                    .edges()
                    .find(|e| is_pick(&Shape::from_edge(e), entity))
                    .map(Target::Edge),
            })
            .collect();
        targets.map_or_else(Measurement::default, |t| {
            modeling_workspace::measure::measure(&t)
        })
    }

    /// The Measure panel beside the left column.
    pub(crate) fn measure_panel(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{column, row, text};
        let tool = self.measure.as_ref()?;
        let mut body = column![text(match tool.picks.len() {
            0 => "Pick a face, edge or point.",
            1 => "Pick a second one to measure between them.",
            _ => "Pick another to measure from the last one.",
        })
        .size(12)
        .color(icara::theme::DISABLED_INK)]
        .spacing(6);
        if !tool.picks.is_empty() {
            let names: Vec<&str> = tool
                .picks
                .iter()
                .map(|pick| match pick {
                    Pick::Entity(e) if e.kind == SubshapeKind::Face => "Face",
                    Pick::Entity(_) => "Edge",
                    Pick::Point(_) => "Point",
                })
                .collect();
            body = body.push(result_row("Selection", names.join(", ")));
        }
        for quantity in &tool.measurement.quantities {
            let (label, value) = match *quantity {
                Quantity::Distance(v) => ("Distance", format!("{} mm", format_value(v))),
                Quantity::Angle(v) => ("Angle", format!("{}\u{b0}", format_value(v))),
                Quantity::Length(v) => ("Length", format!("{} mm", format_value(v))),
                Quantity::Area(v) => ("Area", format!("{} mm\u{b2}", format_value(v))),
                Quantity::Radius(v) => ("Radius", format!("{} mm", format_value(v))),
                Quantity::Diameter(v) => ("Diameter", format!("{} mm", format_value(v))),
                Quantity::Position([x, y, z]) => (
                    "Position",
                    format!(
                        "{}, {}, {} mm",
                        format_value(x),
                        format_value(y),
                        format_value(z)
                    ),
                ),
            };
            body = body.push(result_row(label, value));
        }
        body = body.push(row![icara::pill_button(
            "Close",
            Some(Message::ToggleMeasure)
        )]);
        Some(
            icara::dialog("Measure", body)
                .style(icara::theme::panel_translucent_style)
                .width(icara::DIALOG_WIDTH)
                .into(),
        )
    }

    /// The line of the measured minimum distance, with its value at the middle, unless the picks touch.
    pub(crate) fn measure_overlay(&self) -> Option<iced::Element<'_, Message>> {
        let tool = self.measure.as_ref()?;
        let (from, to) = tool.measurement.line?;
        let distance = tool.measurement.quantities.iter().find_map(|q| match q {
            Quantity::Distance(d) => Some(*d),
            _ => None,
        })?;
        if distance < 1e-9 {
            return None;
        }
        let state = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?;
        let bounds = self.viewport.bounds();
        let from = state.camera.world_to_screen(from, bounds)?;
        let to = state.camera.world_to_screen(to, bounds)?;
        let middle = iced::Point::new(f32::midpoint(from.x, to.x), f32::midpoint(from.y, to.y));
        let label =
            iced::widget::container(icara::theme::tip(format!("{} mm", format_value(distance))))
                .padding(iced::Padding {
                    top: (middle.y + 8.0).max(0.0),
                    left: (middle.x + 8.0).max(0.0),
                    right: 0.0,
                    bottom: 0.0,
                });
        Some(iced::widget::stack![icara::dimension_line(from, to), label].into())
    }
}

fn result_row(label: &str, value: String) -> iced::Element<'_, Message> {
    use iced::widget::{row, text};
    row![
        text(label).size(13).width(iced::Length::Fixed(90.0)),
        text(value).size(13),
    ]
    .into()
}

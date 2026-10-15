//! The Measure tool: pick one or two faces, edges or snap points and read
//! their sizes, distance and angle.

use crate::part::{Message, PartWorkspace, ViewCx};

use crate::part::numbers::Unit;

use modeling_module::expression::AngleUnit;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::topo::name::SubshapeKind;
use modeling_module::topo::registry::NameRegistry;
use modeling_workspace::measure::{Measurement, Quantity, Target};
use modeling_workspace::viewport::state::{
    ModelingViewportState, PickMode, SelectedPick, SharedModel, SnapPick,
};
use occara::shape::Shape;

/// One pick of the Measure tool, in the order they were made.
#[derive(Debug, Clone, PartialEq)]
enum Pick {
    /// Boxed like `Point`, both are large.
    Entity(Box<SelectedPick>),
    Point(Box<SnapPick>),
}

/// The open Measure panel.
#[derive(Debug, Clone, Default)]
pub struct MeasureTool {
    picks: Vec<Pick>,
    measurement: Measurement,
    /// The model `measurement` was taken on, so edits and undo measure again.
    measured: Option<SharedModel>,
}

impl PartWorkspace {
    /// Opens the Measure panel, or closes it when it is open.
    pub(crate) fn toggle_measure(&mut self, cx: &ViewCx<'_>) {
        if self.measure.is_some() {
            self.close_measure(cx);
            return;
        }
        if Self::draft(cx).is_some() || Self::session(cx).active_sketch.is_some() {
            return;
        }
        self.selected_step = None;
        self.pending_step = None;
        self.hide_section_panel(cx);
        self.release_fields(cx);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = PickMode::Measure;
            });
        self.measure = Some(MeasureTool::default());
    }

    pub(crate) fn close_measure(&mut self, cx: &ViewCx<'_>) {
        if self.measure.take().is_some() {
            self.release_fields(cx);
        }
    }

    /// Esc drops the picks, then closes the panel.
    pub(crate) fn escape_measure(&mut self, cx: &ViewCx<'_>) {
        let has_picks = self.measure.as_ref().is_some_and(|m| !m.picks.is_empty());
        if has_picks {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.selected.clear();
                    s.picked_snaps.clear();
                });
        } else {
            self.close_measure(cx);
        }
    }

    /// Follows the viewport picks, keeping the two newest, and measures them when they change.
    pub(crate) fn sync_measure(&mut self, cx: &ViewCx<'_>) {
        let Some(tool) = &self.measure else {
            return;
        };
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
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
            .map(|entity| Pick::Entity(Box::new(entity)))
            .chain(
                state
                    .picked_snaps
                    .iter()
                    .cloned()
                    .map(|snap| Pick::Point(Box::new(snap))),
            )
            .collect();
        let mut picks: Vec<Pick> = tool
            .picks
            .iter()
            .filter(|p| current.contains(p))
            .cloned()
            .collect();
        picks.extend(current.into_iter().filter(|p| !tool.picks.contains(p)));
        let model = state.model;
        let mut dropped: Vec<Pick> = picks.drain(..picks.len().saturating_sub(2)).collect();
        let unchanged = picks == tool.picks && model == tool.measured;
        let mut targets = Vec::new();
        if let (false, Some(model)) = (unchanged, &model) {
            picks.retain(|pick| {
                target(&model.0, pick).map_or_else(
                    || {
                        dropped.push(pick.clone());
                        false
                    },
                    |t| {
                        targets.push(t);
                        true
                    },
                )
            });
        }
        if !dropped.is_empty() {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    for pick in &dropped {
                        match pick {
                            Pick::Entity(entity) => {
                                s.selected.remove(entity);
                            }
                            Pick::Point(point) => s.picked_snaps.retain(|p| p != point.as_ref()),
                        }
                    }
                });
        }
        if unchanged {
            return;
        }
        let measurement = modeling_workspace::measure::measure(&targets);
        self.measure = Some(MeasureTool {
            picks,
            measurement,
            measured: model,
        });
    }
}

/// The geometry of `pick` in `built`, `None` when the picked face or edge is gone.
fn target(built: &BuiltModel, pick: &Pick) -> Option<Target> {
    let is_pick = |sub: &Shape, pick: &SelectedPick| {
        built.names.name_of(sub) == Some(&pick.name)
            && NameRegistry::fingerprint(sub) == pick.fingerprint
    };
    match pick {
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
    }
}

impl PartWorkspace {
    /// The Measure panel beside the left column.
    pub(crate) fn measure_panel<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        use iced::widget::{column, row, text};
        let tool = self.measure.as_ref()?;
        let mut body = column![text(match tool.picks.len() {
            0 => "Pick a face, edge or point.",
            1 => "Pick a second one to measure between them.",
            _ => "Pick another to measure from the last one.",
        })
        .size(icara::theme::TEXT_SMALL)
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
        let length = |v: f64| Self::value_text(cx, Unit::Millimeter, v);
        let suffix = Self::units(cx).length.suffix();
        for quantity in &tool.measurement.quantities {
            let (label, value) = match *quantity {
                Quantity::Distance(v) => ("Distance", format!("{} {suffix}", length(v))),
                Quantity::Angle(v) => {
                    let angle = Self::units(cx).angle;
                    let space = if angle == AngleUnit::Degree { "" } else { " " };
                    let value = Self::value_text(cx, Unit::Degree, v);
                    ("Angle", format!("{value}{space}{}", angle.suffix()))
                }
                Quantity::Length(v) => ("Length", format!("{} {suffix}", length(v))),
                Quantity::Area(v) => {
                    let area = v / Self::units(cx).length.millimeters().powi(2);
                    let area = Self::shown_text(cx, Unit::Millimeter, area);
                    ("Area", format!("{area} {suffix}\u{b2}"))
                }
                Quantity::Radius(v) => ("Radius", format!("{} {suffix}", length(v))),
                Quantity::Diameter(v) => ("Diameter", format!("{} {suffix}", length(v))),
                Quantity::Position([x, y, z]) => (
                    "Position",
                    format!("{}, {}, {} {suffix}", length(x), length(y), length(z)),
                ),
            };
            body = body.push(result_row(label, value));
        }
        body = body.push(row![icara::pill_button(
            "Close",
            Some(Message::ToggleMeasure)
        )]);
        Some(
            icara::panel("Measure", body)
                .style(icara::theme::panel_translucent_style)
                .width(crate::part::design_panel::DIALOG_WIDTH)
                .into(),
        )
    }

    /// The line of the measured minimum distance, with its value at the middle, unless the picks touch.
    pub(crate) fn measure_overlay<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let tool = self.measure.as_ref()?;
        let (from, to) = tool.measurement.line?;
        let distance = tool.measurement.quantities.iter().find_map(|q| match q {
            Quantity::Distance(d) => Some(*d),
            _ => None,
        })?;
        if distance < 1e-9 {
            return None;
        }
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let bounds = cx.viewport.bounds();
        let from = state.camera.world_to_screen(from, bounds)?;
        let to = state.camera.world_to_screen(to, bounds)?;
        let middle = iced::Point::new(f32::midpoint(from.x, to.x), f32::midpoint(from.y, to.y));
        let label = format!(
            "{} {}",
            Self::value_text(cx, Unit::Millimeter, distance),
            Self::units(cx).length.suffix()
        );
        let label = iced::widget::container(icara::tip(label)).padding(iced::Padding {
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
        text(label)
            .size(icara::theme::TEXT_BODY)
            .width(iced::Length::Fixed(90.0)),
        text(value).size(icara::theme::TEXT_BODY),
    ]
    .into()
}

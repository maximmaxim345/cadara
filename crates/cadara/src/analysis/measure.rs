//! The Measure tool: pick one or two faces, edges or snap points and read
//! their sizes, distance and angle.

use crate::analysis::{Analysis, AnalysisMessage};

use modeling_module::expression::{AngleUnit, Units};
use modeling_module::number::Unit;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::topo::name::SubshapeKind;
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
    /// An instance selected as a whole part.
    Part(uuid::Uuid),
}

/// The open Measure panel.
#[derive(Debug, Clone, Default)]
pub struct MeasureTool {
    picks: Vec<Pick>,
    measurement: Measurement,
    /// The model `measurement` was taken on, so edits and undo measure again.
    measured: Option<SharedModel>,
}

impl Analysis {
    /// Whether the Measure panel is open.
    pub const fn measuring(&self) -> bool {
        self.measure.is_some()
    }

    /// Opens the Measure panel, or closes it when it is open.
    pub(crate) fn toggle_measure(&mut self, viewport: &viewport::Viewport) {
        if self.close_measure(viewport) {
            return;
        }
        self.hide_section_panel(viewport);
        viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = PickMode::Measure;
            });
        self.measure = Some(MeasureTool::default());
    }

    /// Closes the Measure panel and drops its picks, `false` when it was not open.
    pub fn close_measure(&mut self, viewport: &viewport::Viewport) -> bool {
        if self.measure.take().is_none() {
            return false;
        }
        viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.pick_mode = PickMode::Normal;
                s.selected.clear();
                s.picked_snaps.clear();
                s.selected_parts.clear();
            });
        true
    }

    /// Esc drops the picks, then closes the panel, `false` when it was not open.
    pub fn escape_measure(&mut self, viewport: &viewport::Viewport) -> bool {
        let Some(tool) = &self.measure else {
            return false;
        };
        if tool.picks.is_empty() {
            self.close_measure(viewport);
        } else {
            viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.selected.clear();
                    s.picked_snaps.clear();
                    s.selected_parts.clear();
                });
        }
        true
    }

    /// Follows the viewport picks, keeping the two newest, and measures them when they change.
    pub fn sync_measure(&mut self, viewport: &viewport::Viewport) {
        let Some(tool) = &self.measure else {
            return;
        };
        let Some(state) = viewport.state.plugin_state::<ModelingViewportState>() else {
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
            .chain(state.selected_parts.iter().copied().map(Pick::Part))
            .collect();
        let mut picks: Vec<Pick> = tool
            .picks
            .iter()
            .filter(|p| current.contains(p))
            .cloned()
            .collect();
        picks.extend(current.into_iter().filter(|p| !tool.picks.contains(p)));
        let model = state.model.clone();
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
            viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    for pick in &dropped {
                        match pick {
                            Pick::Entity(entity) => {
                                s.selected.remove(entity);
                            }
                            Pick::Point(point) => s.picked_snaps.retain(|p| p != point.as_ref()),
                            Pick::Part(part) => s.selected_parts.retain(|p| p != part),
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
        built.names.live_of(sub) == Some((&pick.name, pick.fingerprint))
    };
    match pick {
        Pick::Point(snap) => Some(Target::Point(snap.point.at.as_dvec3().into())),
        Pick::Part(part) => built
            .occurrences
            .iter()
            .find(|o| o.id == *part)?
            .placed()
            .map(|(shape, _)| Target::Part(shape)),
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

impl Analysis {
    /// The Measure panel, naming picked parts with `part_name`.
    pub fn measure_panel(
        &self,
        units: Units,
        part_name: impl Fn(uuid::Uuid) -> String,
    ) -> Option<icara::Dialog<'_, AnalysisMessage>> {
        use iced::widget::{column, row, text};
        let tool = self.measure.as_ref()?;
        let mut body = column![text(match tool.picks.len() {
            0 => "Pick a face, edge or point.",
            1 => "Pick a second one to measure between them.",
            _ => "Pick another to start a new measurement.",
        })
        .size(icara::theme::TEXT_SMALL)
        .color(icara::theme::DISABLED_INK)]
        .spacing(6);
        if !tool.picks.is_empty() {
            let names: Vec<String> = tool
                .picks
                .iter()
                .map(|pick| match pick {
                    Pick::Entity(e) if e.kind == SubshapeKind::Face => "Face".into(),
                    Pick::Entity(_) => "Edge".into(),
                    Pick::Point(_) => "Point".into(),
                    Pick::Part(part) => part_name(*part),
                })
                .collect();
            body = body.push(result_row("Selection", names.join(", ")));
        }
        let length = |v: f64| crate::ui::numbers::value_text(units, Unit::Millimeter, v);
        let suffix = units.length.suffix();
        for quantity in &tool.measurement.quantities {
            let (label, value) = match *quantity {
                Quantity::Distance(v) => ("Distance", format!("{} {suffix}", length(v))),
                Quantity::Angle(v) => {
                    let space = if units.angle == AngleUnit::Degree {
                        ""
                    } else {
                        " "
                    };
                    let value = crate::ui::numbers::value_text(units, Unit::Degree, v);
                    ("Angle", format!("{value}{space}{}", units.angle.suffix()))
                }
                Quantity::Length(v) => ("Length", format!("{} {suffix}", length(v))),
                Quantity::Area(v) => {
                    let area = v / units.length.millimeters().powi(2);
                    let area = crate::ui::numbers::shown_text(units, Unit::Millimeter, area);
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
        Some(
            icara::Dialog::new("Measure", body).footer(row![icara::pill_button(
                "Close",
                Some(AnalysisMessage::ToggleMeasure)
            )]),
        )
    }

    /// The line of the measured minimum distance, with its value at the middle, unless the picks touch.
    pub fn measure_overlay<'a>(
        &'a self,
        viewport: &viewport::Viewport,
        units: Units,
    ) -> Option<iced::Element<'a, AnalysisMessage>> {
        let tool = self.measure.as_ref()?;
        let (from, to) = tool.measurement.line?;
        let distance = tool.measurement.quantities.iter().find_map(|q| match q {
            Quantity::Distance(d) => Some(*d),
            _ => None,
        })?;
        if distance < 1e-9 {
            return None;
        }
        let state = viewport.state.plugin_state::<ModelingViewportState>()?;
        let bounds = viewport.bounds();
        let from = state.camera.world_to_screen(from, bounds)?;
        let to = state.camera.world_to_screen(to, bounds)?;
        let middle = iced::Point::new(f32::midpoint(from.x, to.x), f32::midpoint(from.y, to.y));
        let label = format!(
            "{} {}",
            crate::ui::numbers::value_text(units, Unit::Millimeter, distance),
            units.length.suffix()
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

fn result_row(label: &str, value: String) -> iced::Element<'_, AnalysisMessage> {
    use iced::widget::{row, text};
    row![
        text(label)
            .size(icara::theme::TEXT_BODY)
            .width(iced::Length::Fixed(90.0)),
        text(value).size(icara::theme::TEXT_BODY),
    ]
    .into()
}

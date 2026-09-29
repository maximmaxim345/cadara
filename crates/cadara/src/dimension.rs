//! The ruler on a dimensionable selection and turning it into a dimension.

use crate::sketch_dialog::format_number;
use crate::{App, Message};
use modeling_module::operation::sketch::Point2D;
use modeling_module::session_data::{ConstraintKind, SketchTool};
use modeling_workspace::viewport::ruler::{self, Measure, Ruler};
use modeling_workspace::viewport::state::ModelingViewportState;

/// A ruler whose value is being typed.
#[derive(Debug, Clone, PartialEq)]
pub struct DimensionEdit {
    pub ruler: Ruler,
    pub input: String,
}

const fn ruler_input_id() -> iced::widget::Id {
    iced::widget::Id::new("ruler-input")
}

/// The value with its unit, as rulers and dimensions show it.
pub fn measure_label(measure: Measure, value: f64) -> String {
    let number = format_number(value);
    match measure {
        Measure::Length => format!("{number} mm"),
        Measure::Diameter => format!("\u{2300} {number} mm"),
        Measure::Radius => format!("R {number} mm"),
    }
}

impl App {
    /// The ruler of the current selection in the drafted sketch.
    pub(crate) fn ruler(&self) -> Option<Ruler> {
        let (_, sketch) = self.active_sketch().filter(|(id, _)| self.drafting(*id))?;
        if self.session().active_tool != SketchTool::Select {
            return None;
        }
        let state = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?;
        ruler::measure(&sketch, &state.sketch_selection)
    }

    /// Opens the value field over the selection's ruler, prefilled and selected.
    pub(crate) fn convert_ruler(&mut self) -> iced::Task<Message> {
        let Some(ruler) = self.ruler() else {
            return iced::Task::none();
        };
        self.dimension_edit = Some(DimensionEdit {
            input: format_number(ruler.value),
            ruler,
        });
        self.set_ruler_editing(true);
        iced::Task::batch([
            iced::widget::operation::focus(ruler_input_id()),
            iced::widget::operation::select_all(ruler_input_id()),
        ])
    }

    fn set_ruler_editing(&self, editing: bool) {
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.ruler_editing = editing);
    }

    /// Turns the typed ruler value into a dimension. Invalid text keeps the field open.
    pub(crate) fn commit_ruler(&mut self) {
        let Some(edit) = &self.dimension_edit else {
            return;
        };
        let Some(value) = crate::dialogs::parse_length(&edit.input).filter(|v| *v > 0.0) else {
            return;
        };
        let constraint = edit.ruler.constraint_with(value);
        self.drop_ruler_edit();
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.sketch_selection.clear());
        self.add_constraints(ConstraintKind::Dimension, vec![constraint]);
    }

    /// Closes the value field without a dimension. Returns whether one was open.
    pub(crate) fn drop_ruler_edit(&mut self) -> bool {
        self.set_ruler_editing(false);
        self.dimension_edit.take().is_some()
    }

    /// Clicking away from the ruler commits its typed value. Runs every tick.
    pub(crate) fn sync_ruler_edit(&mut self) {
        let Some(edit) = &self.dimension_edit else {
            return;
        };
        if self.ruler().as_ref() != Some(&edit.ruler) {
            let edit = edit.clone();
            self.drop_ruler_edit();
            let Some(value) = crate::dialogs::parse_length(&edit.input).filter(|v| *v > 0.0) else {
                return;
            };
            self.add_constraints(
                ConstraintKind::Dimension,
                vec![edit.ruler.constraint_with(value)],
            );
        }
    }

    /// The ruler's value label, or its value field while typing, next to the geometry.
    pub(crate) fn ruler_overlay(&self) -> Option<iced::Element<'_, Message>> {
        let ruler = self.ruler()?;
        let state = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?;
        let frame = state.last_sketch_frame.clone()?;
        let bounds = self.viewport.bounds();
        let world_per_px = f64::from(state.camera.world_per_pixel(bounds.height.max(1.0)));
        let (a, b) = ruler.line(ruler::OFFSET_PX * world_per_px);
        let anchor = if ruler.measure == Measure::Length {
            Point2D::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y))
        } else {
            b
        };
        let world = frame.lift(anchor);
        let at = state
            .camera
            .world_to_screen([world.x(), world.y(), world.z()], bounds)?;
        let content: iced::Element<'_, Message> = match &self.dimension_edit {
            Some(edit) => iced::widget::container(
                icara::value_field("", &edit.input, "mm")
                    .id(ruler_input_id())
                    .on_input(Message::RulerInput)
                    .on_submit(Message::CommitRuler)
                    .error(
                        crate::dialogs::parse_length(&edit.input)
                            .is_none()
                            .then_some("Enter a length"),
                    ),
            )
            .width(130)
            .into(),
            None => icara::pill_button(
                format!("{}  +", measure_label(ruler.measure, ruler.value)),
                Some(Message::ConvertRuler),
            )
            .into(),
        };
        Some(
            iced::widget::container(icara::shield(content))
                .padding(iced::Padding {
                    top: (at.y - 14.0).max(0.0),
                    left: (at.x + 8.0).max(0.0),
                    right: 0.0,
                    bottom: 0.0,
                })
                .into(),
        )
    }
}

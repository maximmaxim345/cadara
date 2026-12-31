//! The ruler on a dimensionable selection and turning it into a dimension.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::tool::sketch_names::collapse_notice;
use workspace::Read;

use crate::constraint_tool::{Added, ConstraintMessage};
use crate::numbers::{Field, Input, Unit};
use crate::sketch::SketchMessage;

use modeling_module::expression::{Expression, Units};
use modeling_module::operation::sketch::{Point2D, Sketch, SketchConstraint, SketchEntity};
use modeling_module::operation::sketch_commit::{
    constraint_value, drive_dimension, driven_dimension, set_dimension_value, DriveError,
    ValueError,
};
use modeling_module::operation::sketch_solve::TOO_LARGE_TO_SOLVE;
use modeling_module::session_data::{ConstraintKind, SketchTool};
use modeling_workspace::viewport::dimension_layout::{self, DimensionDrag, Placed};
use modeling_workspace::viewport::outbox::ViewRequest;
#[cfg(debug_driver)]
use modeling_workspace::viewport::picking::screen_ray;
use modeling_workspace::viewport::ruler::{self, Measure, Ruler};
#[cfg(debug_driver)]
use modeling_workspace::viewport::sketch_mode::cursor_on_plane;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_floor;
use uuid::Uuid;

/// A dimension whose value is being typed.
#[derive(Debug, Clone, PartialEq)]
pub struct DimensionEdit {
    pub ruler: Ruler,
    pub input: String,
    /// Where the Dimension tool put the value, `None` for the selection's ruler.
    pub placed: Option<Point2D>,
    /// The dimension being changed, `None` for one about to be added.
    pub existing: Option<Uuid>,
    /// Kept open after its selection ruler went away, so it commits only on Enter or a click away.
    pub detached: bool,
    /// The field's label when it opened, which changes once the line it measures is deleted.
    pub name: &'static str,
    /// A click kept the field open with text it can't read, so it takes the keyboard back.
    pub refocus: bool,
}

/// Width of a dimension's value field with its label.
const FIELD_WIDTH: f32 = 190.0;
/// Gap between a dimension's value field and its buttons.
const FIELD_SPACING: f32 = 2.0;
/// Where a dimension's value field sits relative to its anchor, its box centered over it.
const FIELD_OFFSET: iced::Vector = iced::Vector::new(-(FIELD_WIDTH - 63.0), -17.0);

/// Where a pill showing `text` sits relative to its anchor, centered over it by its estimated width.
#[allow(clippy::cast_possible_truncation)]
pub fn pill_offset(text: &str) -> iced::Vector {
    iced::Vector::new(
        -dimension_layout::pill_width(text) as f32 / 2.0,
        -icara::density::height(24.0) / 2.0,
    )
}

/// Width of an [`icara::pill_button`] showing `text` on one line, as drawn.
pub fn drawn_pill_width(text: &str) -> f32 {
    icara::text_width(text, icara::theme::TEXT_BODY).ceil() + 20.0
}

/// `content` at `top_left`, moved inside the view by its drawn `width` and the `height` it
/// needs below, against the right edge when it reaches past it, so it never wraps, and above
/// the suggestion bar where it would lie under it while `bar_shown`.
pub fn inside_view<'a>(
    cx: &ViewCx<'_>,
    content: iced::Element<'a, Message>,
    top_left: iced::Point,
    width: f32,
    height: f32,
    bar_shown: bool,
) -> iced::Element<'a, Message> {
    use iced::widget::container;
    let bounds = cx.viewport.bounds();
    let mut top = top_left.y.min(bounds.height - height).max(0.0);
    let left = top_left.x.max(0.0);
    let right_edge = left + width > bounds.width;
    let shown_left = if right_edge {
        bounds.width - width
    } else {
        left
    };
    let bar = workspace_kit::view_frame::suggestion_bar_cover(
        cx.viewport,
        &PartWorkspace::dialog_layout(cx),
        Some(cx.shared.dialog_height),
    );
    if bar_shown {
        let bar = iced::Rectangle {
            x: bar.x * bounds.width,
            y: bar.y * bounds.height,
            width: bar.width * bounds.width,
            height: bar.height * bounds.height,
        };
        top = value_floor::top_above(iced::Point::new(shown_left, top), width, height, bar);
    }
    let layer = container(content).padding(iced::Padding {
        top,
        left: if right_edge { 0.0 } else { left },
        right: 0.0,
        bottom: 0.0,
    });
    if right_edge {
        layer
            .width(iced::Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .into()
    } else {
        layer.into()
    }
}

const fn ruler_input_id() -> iced::widget::Id {
    iced::widget::Id::new("ruler-input")
}

const fn measure_name(measure: Measure) -> &'static str {
    match measure {
        Measure::Length => "Length",
        Measure::Diameter => "Diameter",
        Measure::Radius => "Radius",
        Measure::Angle => "Angle",
    }
}

const fn measure_unit(measure: Measure) -> Unit {
    match measure {
        Measure::Angle => Unit::Degree,
        Measure::Length | Measure::Diameter | Measure::Radius => Unit::Millimeter,
    }
}

impl PartWorkspace {
    /// The value with its unit, as rulers and dimensions show it.
    pub(crate) fn measure_label(cx: &ViewCx<'_>, measure: Measure, value: f64) -> String {
        let unit = measure_unit(measure);
        let number = Self::value_text(cx, unit, value);
        let units = Self::units(cx);
        let suffix = match unit {
            Unit::Degree => units.angle.suffix(),
            _ => units.length.suffix(),
        };
        match measure {
            Measure::Diameter => format!("\u{2300} {number} {suffix}"),
            Measure::Radius => format!("R {number} {suffix}"),
            Measure::Angle if suffix == "\u{b0}" => format!("{number}{suffix}"),
            Measure::Length | Measure::Angle => format!("{number} {suffix}"),
        }
    }

    /// What a ruler's value field is labeled: Distance for a length that is not one line's.
    fn ruler_name(cx: &ViewCx<'_>, ruler: &Ruler) -> &'static str {
        let line_length = |a: Uuid, b: Uuid| {
            Self::active_sketch(cx).is_some_and(|(_, sketch)| {
                sketch.entities.iter().any(|(_, entity)| {
                    matches!(*entity, SketchEntity::Line { start, end }
                        if (start, end) == (a, b) || (end, start) == (a, b))
                })
            })
        };
        match ruler.constraint {
            SketchConstraint::PointLineDistance { .. } => "Distance",
            SketchConstraint::Distance { a, b, .. } if !line_length(a, b) => "Distance",
            _ => measure_name(ruler.measure),
        }
    }

    /// The text a dimension's value field opens with: its expression, else its value.
    pub(crate) fn dimension_text(cx: &ViewCx<'_>, ruler: &Ruler, existing: Option<Uuid>) -> String {
        Self::dimension_text_in(cx, Self::units(cx), ruler, existing)
    }

    /// [`Self::dimension_text`] of a document in `units`.
    pub(crate) fn dimension_text_in(
        cx: &ViewCx<'_>,
        units: Units,
        ruler: &Ruler,
        existing: Option<Uuid>,
    ) -> String {
        let unit = measure_unit(ruler.measure);
        existing
            .and_then(|id| {
                let (step_id, _) = Self::active_sketch(cx)?;
                let step = Self::step(cx, step_id)?;
                step.formula(&Input::Dimension(id))
                    .map(|e| e.text_in(units, Some(unit), &Self::scope_parameters(cx)))
            })
            .unwrap_or_else(|| workspace_kit::ui::numbers::value_text(units, unit, ruler.value))
    }

    /// The ruler of the current selection in the drafted sketch.
    pub(crate) fn ruler(cx: &ViewCx<'_>) -> Option<Ruler> {
        let (_, sketch) = Self::active_sketch(cx).filter(|(id, _)| Self::drafting(cx, *id))?;
        if Self::session(cx).active_tool != SketchTool::Select {
            return None;
        }
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        ruler::measure(&sketch, &state.tools.sketch_selection)
    }

    pub(crate) fn ruler_text(cx: &ViewCx<'_>, ruler: &Ruler) -> String {
        format!("{}  +", Self::measure_label(cx, ruler.measure, ruler.value))
    }

    /// Tells the viewport the size of the selection ruler's value pill, kept while its value is typed.
    pub(crate) fn sync_ruler_pill(&self, cx: &ViewCx<'_>) {
        if self.dimension_edit.is_some() {
            return;
        }
        let pill = Self::ruler(cx).map(|ruler| {
            (
                dimension_layout::pill_width(&Self::ruler_text(cx, &ruler)),
                f64::from(icara::density::height(24.0)),
            )
        });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.ruler_pill = pill);
    }

    /// Opens the value field over the selection's ruler, prefilled and selected.
    pub(crate) fn convert_ruler(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        let Some(ruler) = Self::ruler(&cx.read()) else {
            return iced::Task::none();
        };
        self.open_edit(cx, ruler, None, None)
    }

    /// Opens the value field of an existing dimension over its value.
    pub(crate) fn edit_dimension(&mut self, cx: &mut Cx<'_>, id: Uuid) -> iced::Task<Message> {
        if !self.finish_dimension_edit(cx) {
            return iced::Task::none();
        }
        let Some((_, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(i, _)| Self::drafting(&cx.read(), *i))
        else {
            return iced::Task::none();
        };
        let Some(placed) = Self::dimension_layout(&cx.read(), &sketch)
            .into_iter()
            .find(|p| p.id == id)
        else {
            return iced::Task::none();
        };
        self.open_edit(cx, placed.ruler, placed.at, Some(id))
    }

    fn open_edit(
        &mut self,
        cx: &mut Cx<'_>,
        ruler: Ruler,
        placed: Option<Point2D>,
        existing: Option<Uuid>,
    ) -> iced::Task<Message> {
        if !self.finish_dimension_edit(cx) {
            return iced::Task::none();
        }
        if existing.is_none() && self.add_driven(cx, &ruler, placed) {
            return iced::Task::none();
        }
        let constraint = ruler.constraint.clone();
        self.params.typing = None;
        self.dimension_edit = Some(DimensionEdit {
            input: Self::dimension_text(&cx.read(), &ruler, existing),
            name: Self::ruler_name(&cx.read(), &ruler),
            ruler,
            placed,
            existing,
            detached: false,
            refocus: false,
        });
        let field = (existing, Self::field_box(existing));
        Self::set_dimension_preview(&cx.read(), Some((constraint, placed)), Some(field));
        iced::Task::batch([
            icara::system_keyboard::focus(ruler_input_id()),
            iced::widget::operation::select_all(ruler_input_id()),
        ])
    }

    /// Opens the value field where the Dimension tool placed its value.
    pub(crate) fn apply_dimension_placement(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        let placed = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .take(|request| match request {
                        ViewRequest::DimensionPlaced(constraints, at) => {
                            Some((constraints.clone(), *at))
                        }
                        _ => None,
                    })
                    .pop()
            })
            .flatten();
        let Some((constraints, at)) = placed else {
            return iced::Task::none();
        };
        let Some((_, sketch)) = Self::active_sketch(&cx.read()) else {
            return iced::Task::none();
        };
        let sketch = Self::model_picks(&cx.read()).onto(&sketch);
        constraints
            .first()
            .and_then(|c| Ruler::of(&sketch, &ruler::placed_axis(&sketch, c, at)))
            .map_or_else(iced::Task::none, |ruler| {
                self.open_edit(cx, ruler, Some(at), None)
            })
    }

    /// Adds the ruler's dimension as driven when the sketch already defines it.
    fn add_driven(&mut self, cx: &mut Cx<'_>, ruler: &Ruler, placed: Option<Point2D>) -> bool {
        let Some((step_id, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return false;
        };
        let model = Self::model_picks(&cx.read());
        let placement = placed.map(|at| ruler.click_placement(at));
        let Some(changes) = driven_dimension(&model.onto(&sketch), &ruler.constraint, placement)
        else {
            return false;
        };
        Self::edit_sketch(cx, step_id, model.stored_in(changes));
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.tools.sketch_selection.clear();
            });
        self.notify("Driven dimension: the sketch already defines this".into());
        true
    }

    /// The box of the field typing a dimension with its buttons, around the spot of its value.
    fn field_box(existing: Option<Uuid>) -> iced::Rectangle {
        let buttons = u8::from(icara::density::touch()) + u8::from(existing.is_some());
        iced::Rectangle {
            x: FIELD_OFFSET.x,
            y: FIELD_OFFSET.y,
            width: f32::from(buttons).mul_add(
                icara::density::width(icara::ICON_PILL_WIDTH) + FIELD_SPACING,
                FIELD_WIDTH,
            ),
            height: icara::density::height(icara::VALUE_BOX_HEIGHT),
        }
    }

    /// Shows the lines of `preview` in the view, run to the box of its `field`, which changes the
    /// dimension beside it.
    fn set_dimension_preview(
        cx: &ViewCx<'_>,
        preview: Option<(SketchConstraint, Option<Point2D>)>,
        field: Option<(Option<Uuid>, iced::Rectangle)>,
    ) {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.dimension_preview = preview;
                s.inbox.dimension_field = field;
            });
    }

    /// Applies the typed value to the new or existing dimension. Invalid text keeps the field open.
    /// With `entered` (Enter, not a click away) a driven dimension tries to drive at an unchanged value too.
    pub(crate) fn commit_ruler(&mut self, cx: &mut Cx<'_>, entered: bool) {
        let Some(edit) = &self.dimension_edit else {
            return;
        };
        let Some(value) = self.parse_field(&cx.read(), Field::Dimension, &edit.input) else {
            if let Some(open) = &mut self.dimension_edit {
                open.refocus = true;
            }
            return;
        };
        let (constraint, placed) = (edit.ruler.constraint_with(value), edit.placed);
        let before = Self::active_sketch(&cx.read());
        let expression = Self::typed_expression(&cx.read(), &edit.input);
        if let Some(id) = edit.existing {
            let typed = edit.input != Self::dimension_text(&cx.read(), &edit.ruler, Some(id));
            self.drop_ruler_edit(&cx.read());
            let changed = if Self::active_sketch(&cx.read()).is_some_and(|(_, s)| s.is_driven(id)) {
                (typed || entered) && self.make_driving(cx, id, &constraint)
            } else {
                typed && self.set_dimension_value(cx, id, &constraint)
            };
            if changed {
                Self::set_sketch_expression(cx, Input::Dimension(id), expression);
                Self::follow_typed_change(&cx.read(), before);
            }
            return;
        }
        let typed = edit.input != Self::dimension_text(&cx.read(), &edit.ruler, None);
        self.drop_ruler_edit(&cx.read());
        if placed.is_none() {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.tools.sketch_selection.clear();
                });
        }
        if let Added::Constraint(id) = self.add_constraints_placed(
            cx,
            ConstraintKind::Dimension,
            vec![constraint],
            placed,
            typed,
        ) {
            Self::set_sketch_expression(cx, Input::Dimension(id), expression);
            Self::follow_typed_change(&cx.read(), before);
        }
    }

    /// Zooms out once the typed change of the sketch shown as `before` shows, when what it changed leaves the free part of the view.
    fn follow_typed_change(cx: &ViewCx<'_>, before: Option<(Uuid, Sketch)>) {
        if let Some((step_id, before)) = before {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.follow_sketch_change(step_id, before, None);
                });
        }
    }

    /// Commits the open value field, `false` when its text doesn't read and it stays open.
    pub(crate) fn finish_dimension_edit(&mut self, cx: &mut Cx<'_>) -> bool {
        self.commit_ruler(cx, false);
        self.dimension_edit.is_none()
    }

    /// Gives the keyboard back to the value field a click left open with text it can't read.
    pub(crate) fn keep_dimension_keyboard(&mut self) -> iced::Task<Message> {
        if self
            .dimension_edit
            .as_mut()
            .is_some_and(|edit| std::mem::take(&mut edit.refocus))
        {
            icara::system_keyboard::focus(ruler_input_id())
                .chain(iced::widget::operation::move_cursor_to_end(ruler_input_id()))
        } else {
            iced::Task::none()
        }
    }

    /// Whether the open value field holds text that doesn't read.
    pub(crate) fn dimension_unreadable(&self, cx: &ViewCx<'_>) -> bool {
        self.dimension_edit.as_ref().is_some_and(|edit| {
            self.parse_field(cx, Field::Dimension, &edit.input)
                .is_none()
        })
    }

    fn set_sketch_expression(cx: &mut Cx<'_>, input: Input, expression: Option<Expression>) {
        if let Some((step_id, _)) = Self::active_sketch(&cx.read()) {
            Self::set_step_expression(cx, step_id, input, expression);
        }
    }

    /// Makes driven dimension `id` drive at the constraint's value, when it takes freedom and the value is reachable.
    fn make_driving(&mut self, cx: &mut Cx<'_>, id: Uuid, constraint: &SketchConstraint) -> bool {
        let Some((step_id, sketch)) = Self::active_sketch(&cx.read()) else {
            return false;
        };
        let Some(value) = constraint_value(constraint) else {
            self.notify("Still defined by other constraints".into());
            return false;
        };
        let changes = match drive_dimension(&sketch, id, value) {
            Ok(changes) => changes,
            Err(DriveError::Defined(defining)) => {
                let names: Vec<String> = defining
                    .iter()
                    .map(|c| Self::conflict_name(&cx.read(), step_id, &sketch, *c))
                    .collect();
                let text = if names.is_empty() {
                    "Still defined by other constraints".into()
                } else {
                    format!("Still defined by {}", names.join(", "))
                };
                self.notify_conflicts(text, defining);
                return false;
            }
        };
        if let Some(collapse) = Self::edit_sketch_keeping_shape(cx, step_id, changes) {
            self.notify(collapse_notice(&sketch, &collapse));
            return false;
        }
        true
    }

    /// Changes a dimension's value unless the other constraints cannot reach it.
    fn set_dimension_value(
        &mut self,
        cx: &mut Cx<'_>,
        id: Uuid,
        constraint: &SketchConstraint,
    ) -> bool {
        let Some((step_id, sketch)) = Self::active_sketch(&cx.read()) else {
            return false;
        };
        let Some(value) = constraint_value(constraint) else {
            return false;
        };
        let changes = match set_dimension_value(&sketch, id, value) {
            Ok(changes) => changes,
            Err(ValueError::Unreachable) => {
                self.notify("The other constraints can't reach this value".into());
                return false;
            }
            Err(ValueError::TooLarge) => {
                self.notify(TOO_LARGE_TO_SOLVE.into());
                return false;
            }
        };
        if let Some(collapse) = Self::edit_sketch_keeping_shape(cx, step_id, changes) {
            self.notify(collapse_notice(&sketch, &collapse));
            return false;
        }
        true
    }

    /// Closes the value field without a dimension. Returns whether one was open.
    pub(crate) fn drop_ruler_edit(&mut self, cx: &ViewCx<'_>) -> bool {
        Self::set_dimension_preview(cx, None, None);
        self.dimension_edit.take().is_some()
    }

    /// Clicking away from the value field commits it, deleting what it measures closes it. Runs after every message.
    pub(crate) fn sync_ruler_edit(&mut self, cx: &mut Cx<'_>, clicked: bool) {
        let measured_gone = self.dimension_edit.as_ref().is_some_and(|edit| {
            Self::active_sketch(&cx.read()).is_some_and(|(_, sketch)| {
                edit.ruler.constraint.measured(&sketch).is_none()
                    || Self::ruler_name(&cx.read(), &edit.ruler) != edit.name
            })
        });
        if measured_gone {
            self.drop_ruler_edit(&cx.read());
            return;
        }
        if clicked
            && self
                .dimension_edit
                .as_ref()
                .is_some_and(|e| e.placed.is_some() || e.existing.is_some() || e.detached)
        {
            self.commit_ruler(cx, false);
        }
        let Some(edit) = self
            .dimension_edit
            .as_ref()
            .filter(|e| e.placed.is_none() && e.existing.is_none() && !e.detached)
        else {
            return;
        };
        if Self::ruler(&cx.read()).as_ref() != Some(&edit.ruler) {
            let edit = edit.clone();
            let Some(value) = self.parse_field(&cx.read(), Field::Dimension, &edit.input) else {
                if let Some(open) = &mut self.dimension_edit {
                    open.detached = true;
                    open.refocus = true;
                }
                return;
            };
            let expression = Self::typed_expression(&cx.read(), &edit.input);
            let typed = edit.input != Self::dimension_text(&cx.read(), &edit.ruler, None);
            self.drop_ruler_edit(&cx.read());
            if let Added::Constraint(id) = self.add_constraints_placed(
                cx,
                ConstraintKind::Dimension,
                vec![edit.ruler.constraint_with(value)],
                None,
                typed,
            ) {
                Self::set_sketch_expression(cx, Input::Dimension(id), expression);
            }
        }
    }

    /// Where the dimensions of `sketch` show their values, as the viewport draws them.
    pub(crate) fn dimension_layout(cx: &ViewCx<'_>, sketch: &Sketch) -> Vec<Placed> {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return vec![];
        };
        let bounds = cx.viewport.bounds();
        let world_per_px = state.view.camera.world_per_pixel(bounds.height.max(1.0));
        let covered = state
            .view
            .last_sketch_frame
            .as_ref()
            .map_or_else(Vec::new, |frame| {
                dimension_layout::covered_on_plane(
                    &state.view.camera,
                    frame,
                    &state.inbox.panel_covers,
                    bounds,
                )
            });
        dimension_layout::shown(&state, sketch, f64::from(world_per_px), &covered)
    }

    /// Holds the value of dimension `id` under the cursor until the button or finger comes up.
    pub(crate) fn grab_dimension(cx: &ViewCx<'_>, id: Uuid) {
        let Some((_, sketch)) = Self::active_sketch(cx).filter(|(i, _)| Self::drafting(cx, *i))
        else {
            return;
        };
        let Some(placed) = Self::dimension_layout(cx, &sketch)
            .into_iter()
            .find(|p| p.id == id)
        else {
            return;
        };
        let world_per_px = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or(1.0, |s| {
                f64::from(
                    s.view
                        .camera
                        .world_per_pixel(cx.viewport.bounds().height.max(1.0)),
                )
            });
        let from = placed
            .at
            .unwrap_or_else(|| placed.ruler.layout(None, ruler::OFFSET_PX * world_per_px).1);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.tools.dimension_drag = Some(DimensionDrag {
                    id,
                    from,
                    press: s.view.cursor_position,
                    at: None,
                });
            });
    }

    /// Opens the grabbed value whose release reached the viewport in the same frame as its press, before the grab.
    pub(crate) fn release_dimension(cx: &ViewCx<'_>) {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if let Some(drag) = s.tools.dimension_drag.take() {
                    s.outbox.replace(ViewRequest::DimensionClicked(drag.id));
                }
            });
    }

    /// Leaves the value of dimension `id` under window point `at`, as one undo step.
    #[cfg(debug_driver)]
    pub(crate) fn move_dimension(cx: &mut Cx<'_>, id: Uuid, at: iced::Point) {
        let Some((step_id, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(i, _)| Self::drafting(&cx.read(), *i))
        else {
            return;
        };
        let bounds = cx.viewport.bounds();
        let point = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| {
                let ray = screen_ray(&s.view.camera, at, bounds);
                cursor_on_plane(&ray, s.view.last_sketch_frame.as_ref()?)
            });
        if let Some(point) = point {
            Self::edit_sketch(cx, step_id, dimension_layout::place(&sketch, id, point));
        }
    }

    /// The boxes on the sketch plane the panels, the dimension values of the active sketch and the glyphs beside its selection cover, as the view draws them.
    pub(crate) fn covered_with_values(cx: &ViewCx<'_>) -> Vec<(Point2D, Point2D)> {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return vec![];
        };
        let Some(frame) = &state.view.last_sketch_frame else {
            return vec![];
        };
        let bounds = cx.viewport.bounds();
        let world_per_px = f64::from(state.view.camera.world_per_pixel(bounds.height.max(1.0)));
        let mut covered = dimension_layout::covered_on_plane(
            &state.view.camera,
            frame,
            &state.inbox.panel_covers,
            bounds,
        );
        if let Some((_, sketch)) = Self::active_sketch(cx) {
            covered.extend(dimension_layout::value_boxes(
                &Self::dimension_layout(cx, &sketch),
                world_per_px,
                &state.inbox.dimension_widths,
                dimension_layout::pill_height_px(state.inbox.touch_density),
            ));
        }
        covered.extend(&state.inbox.glyph_boxes);
        covered
    }

    /// Screen position of a dimension value placed at `placed`, or at its free default spot.
    pub(crate) fn dimension_anchor(
        cx: &ViewCx<'_>,
        ruler: &Ruler,
        placed: Option<Point2D>,
    ) -> Option<iced::Point> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let frame = state.view.last_sketch_frame.clone()?;
        let bounds = cx.viewport.bounds();
        let world_per_px = f64::from(state.view.camera.world_per_pixel(bounds.height.max(1.0)));
        let placed = placed.or_else(|| {
            dimension_layout::ruler_spot(
                ruler,
                &Self::active_sketch(cx)?.1,
                &**cx.view,
                world_per_px,
                state
                    .inbox
                    .ruler_pill
                    .unwrap_or(dimension_layout::DEFAULT_RULER_PILL),
                &Self::covered_with_values(cx),
            )
        });
        let (_, label) = ruler.layout(placed, ruler::OFFSET_PX * world_per_px);
        let world = frame.lift(label);
        state
            .view
            .camera
            .world_to_screen([world.x(), world.y(), world.z()], bounds)
    }

    /// The dimension the Dimension tool's picks complete, waiting for its placement, with where its value follows the cursor.
    fn waiting_dimension(cx: &ViewCx<'_>) -> Option<(Ruler, Option<Point2D>)> {
        if Self::armed_constraint(cx) != Some(ConstraintKind::Dimension) {
            return None;
        }
        let (_, sketch) = Self::active_sketch(cx).filter(|(id, _)| Self::drafting(cx, *id))?;
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let sketch = state.tools.model_picks.onto(&sketch);
        ruler::waiting(
            &sketch,
            &state.tools.constraint_picks,
            state.tools.sketch_cursor,
        )
    }

    /// The value of the dimension waiting for its placement, which lets the placing click through.
    fn waiting_value<'a>(cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let (ruler, placed) = Self::waiting_dimension(cx)?;
        let text = Self::measure_label(cx, ruler.measure, ruler.value);
        let at = Self::dimension_anchor(cx, &ruler, placed)? + pill_offset(&text);
        Some(
            iced::widget::container(icara::pill_button(text, None))
                .padding(iced::Padding {
                    top: at.y.max(0.0),
                    left: at.x.max(0.0),
                    right: 0.0,
                    bottom: 0.0,
                })
                .into(),
        )
    }

    /// The value field while typing a dimension, else the selection ruler's value, else the value of the dimension waiting for its placement.
    pub(crate) fn ruler_overlay<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        if self.dimension_edit.is_none() {
            if let Some(waiting) = Self::waiting_value(cx) {
                return Some(waiting);
            }
        }
        let (content, at, shown): (iced::Element<'_, Message>, _, _) = if let Some(edit) =
            &self.dimension_edit
        {
            (
                iced::widget::row![iced::widget::container(self.number_field(
                    cx,
                    Field::Dimension,
                    Self::ruler_name(cx, &edit.ruler),
                    &edit.input,
                    Some(Message::Sketch(SketchMessage::CommitRuler)),
                    Some(ruler_input_id()),
                ),)
                .padding([3, 8])
                .width(FIELD_WIDTH)
                .style(icara::theme::panel_style)]
                .push(icara::density::touch().then(|| {
                    icara::tooltip(
                        icara::icon_pill_button(
                            icara::Icon::Check,
                            Some(Message::Sketch(SketchMessage::CommitRuler)),
                        ),
                        "Done",
                    )
                }))
                .push(edit.existing.map(|_| {
                    icara::tooltip(
                        icara::icon_pill_button(
                            icara::Icon::Delete,
                            Some(Message::Constraint(ConstraintMessage::DeleteDimension)),
                        ),
                        "Delete dimension",
                    )
                }))
                .spacing(FIELD_SPACING)
                .into(),
                Self::dimension_anchor(cx, &edit.ruler, edit.placed)?,
                Self::field_box(edit.existing),
            )
        } else {
            let ruler = Self::ruler(cx)?;
            let text = Self::ruler_text(cx, &ruler);
            let pill = iced::Rectangle::new(
                iced::Point::ORIGIN + pill_offset(&text),
                iced::Size::new(drawn_pill_width(&text), icara::density::height(24.0)),
            );
            (
                icara::pill_button(text, Some(Message::Sketch(SketchMessage::ConvertRuler))).into(),
                Self::dimension_anchor(cx, &ruler, None)?,
                pill,
            )
        };
        Some(inside_view(
            cx,
            icara::shield(content),
            at + iced::Vector::new(shown.x, shown.y),
            shown.width,
            shown.height,
            self.bar_shown(cx),
        ))
    }
}

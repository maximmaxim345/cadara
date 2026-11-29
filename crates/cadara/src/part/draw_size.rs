//! The sizes of the shape a drawing tool draws: their value pills and typing into them.

use crate::part::dimension::pill_offset;
use crate::part::numbers::{Field, Unit};
use crate::part::{Message, PartWorkspace, ViewCx};
use modeling_module::operation::sketch::Point2D;
use modeling_workspace::viewport::dimension_layout;
use modeling_workspace::viewport::ruler::{Measure, Ruler};
use modeling_workspace::viewport::sketch_mode::{self, size_names, LiveSize};
use modeling_workspace::viewport::state::ModelingViewportState;

/// The text field of the size being typed into.
const DRAW_SIZE_FIELD: &str = "draw-size";
/// Space between the stacked values of a shape without area, which sit one row each below its first point.
const ROW_GAP_PX: f32 = 2.0;

#[derive(Debug, Clone)]
pub enum DrawSizeMessage {
    /// Types into the size with this index, as a click on its pill.
    Edit(usize),
    Text(String),
    /// Enter in the field places the shape.
    Submit,
    /// A press outside the field keeps what was typed.
    Keep,
    /// Esc in the field lets the cursor set the size again.
    Cancel,
}

/// Typing into the sizes of the shape being drawn.
#[derive(Debug, Clone, Default)]
pub struct DrawSize {
    /// The size typing goes to, the one Tab moved to.
    target: usize,
    /// What is typed into the target, while typing.
    text: Option<String>,
}

fn focus_field() -> iced::Task<Message> {
    let id = iced::widget::Id::new(DRAW_SIZE_FIELD);
    iced::widget::operation::focus(id.clone())
        .chain(iced::widget::operation::move_cursor_to_end(id))
}

impl PartWorkspace {
    /// The sizes of the shape following the cursor in the drafted sketch.
    fn live_sizes(cx: &ViewCx<'_>) -> Vec<LiveSize> {
        let session = Self::session(cx);
        let sketching = session
            .active_sketch
            .is_some_and(|id| Self::drafting(cx, id));
        if !sketching || size_names(session.active_tool).is_empty() {
            return vec![];
        }
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| s.tool_state.sizes.clone())
    }

    pub(crate) fn update_draw_size(
        &mut self,
        cx: &ViewCx<'_>,
        message: DrawSizeMessage,
    ) -> iced::Task<Message> {
        match message {
            DrawSizeMessage::Edit(index) => {
                let Some(size) = Self::live_sizes(cx).get(index).cloned() else {
                    return iced::Task::none();
                };
                self.draw_size.target = index;
                let text = Self::value_text(cx, Unit::Millimeter, size.value);
                self.set_draw_size_text(cx, text);
                let id = iced::widget::Id::new(DRAW_SIZE_FIELD);
                return iced::widget::operation::focus(id.clone())
                    .chain(iced::widget::operation::select_all(id));
            }
            DrawSizeMessage::Text(text) => self.set_draw_size_text(cx, text),
            DrawSizeMessage::Submit => {
                return self.place_drawn(cx).unwrap_or_else(iced::Task::none);
            }
            DrawSizeMessage::Keep => match self.draw_size_hint(cx) {
                Some(hint) => self.notify(hint),
                None => self.draw_size.text = None,
            },
            DrawSizeMessage::Cancel => {
                self.cancel_draw_size(cx);
            }
        }
        iced::Task::none()
    }

    /// A digit no field takes while a shape follows the cursor types into its size, `None` while no size shows.
    pub(crate) fn type_draw_size(
        &mut self,
        cx: &ViewCx<'_>,
        text: &str,
    ) -> Option<iced::Task<Message>> {
        if Self::live_sizes(cx).is_empty() {
            return None;
        }
        let typed = format!(
            "{}{text}",
            self.draw_size.text.as_deref().unwrap_or_default()
        );
        self.set_draw_size_text(cx, typed);
        Some(focus_field())
    }

    /// Holds the target size at what `text` gives, at 0 when it gives none so no click places, free while it is empty.
    pub(crate) fn set_draw_size_text(&mut self, cx: &ViewCx<'_>, text: String) {
        let value = (!text.trim().is_empty())
            .then(|| self.parse_field(cx, Field::DrawSize, &text).unwrap_or(0.0));
        self.draw_size.text = Some(text);
        Self::hold_draw_size(cx, self.draw_size.target, value);
    }

    /// Why the text typed into a size gives no size, `None` while it gives one or is empty.
    fn draw_size_hint(&self, cx: &ViewCx<'_>) -> Option<String> {
        let text = self
            .draw_size
            .text
            .as_deref()
            .filter(|t| !t.trim().is_empty())?;
        self.evaluate_field(cx, Field::DrawSize, text).err()
    }

    fn hold_draw_size(cx: &ViewCx<'_>, index: usize, value: Option<f64>) {
        let Some((_, sketch)) = Self::active_sketch(cx) else {
            return;
        };
        let tool = Self::session(cx).active_tool;
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if let Some(at) =
                    sketch_mode::type_size(tool, &mut s.tool_state, index, value, &sketch)
                {
                    s.sketch_cursor = Some(at);
                }
            });
    }

    /// Tab while a shape follows the cursor: keeps what was typed and moves typing to the next size.
    pub(crate) fn tab_draw_size(&mut self, cx: &ViewCx<'_>) -> Option<iced::Task<Message>> {
        let count = Self::live_sizes(cx).len();
        if count == 0 {
            return None;
        }
        self.draw_size.target = (self.draw_size.target + 1) % count;
        Some(if self.draw_size.text.take().is_some() {
            crate::part::value_box::unfocus()
        } else {
            iced::Task::none()
        })
    }

    /// Esc: lets the cursor set the size typed into again, else every held size. Returns whether it freed one.
    pub(crate) fn cancel_draw_size(&mut self, cx: &ViewCx<'_>) -> bool {
        if self.draw_size.text.take().is_some() {
            Self::hold_draw_size(cx, self.draw_size.target, None);
            return true;
        }
        let held: Vec<usize> = Self::held_sizes(cx)
            .iter()
            .enumerate()
            .filter_map(|(i, typed)| typed.map(|_| i))
            .collect();
        for &index in &held {
            Self::hold_draw_size(cx, index, None);
        }
        !held.is_empty()
    }

    fn held_sizes(cx: &ViewCx<'_>) -> [Option<f64>; 2] {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| s.tool_state.typed)
    }

    /// Enter while a size is held: places the shape, or types into a size still at 0. `None` while none is held.
    pub(crate) fn place_drawn(&mut self, cx: &ViewCx<'_>) -> Option<iced::Task<Message>> {
        let sizes = Self::live_sizes(cx);
        if sizes.is_empty() {
            return None;
        }
        if let Some(hint) = self.draw_size_hint(cx) {
            self.notify(hint);
            return Some(iced::Task::none());
        }
        if Self::held_sizes(cx).iter().all(Option::is_none) {
            return None;
        }
        if let Some(missing) = sizes.iter().position(|s| s.value <= 1e-9) {
            self.draw_size.target = missing;
            self.draw_size.text = Some(String::new());
            return Some(focus_field());
        }
        let (step_id, sketch) = Self::active_sketch(cx)?;
        let tool = Self::session(cx).active_tool;
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if let Some(out) = sketch_mode::place_at_cursor(tool, &mut s.tool_state, &sketch) {
                    s.tool_done |= out.finished;
                    s.pending_changes
                        .extend(out.changes.into_iter().map(|c| (step_id, c)));
                }
                s.follow_typed_placement(step_id, &sketch);
            });
        self.draw_size = DrawSize::default();
        Some(crate::part::value_box::unfocus())
    }

    pub(crate) fn draw_size_text(&self) -> Option<String> {
        self.draw_size.text.clone()
    }

    /// Ends typing once no shape follows the cursor.
    pub(crate) fn sync_draw_size(&mut self, cx: &ViewCx<'_>) {
        if Self::live_sizes(cx).is_empty() {
            self.draw_size = DrawSize::default();
        }
    }

    /// Where the view shows the sketch point `at`.
    fn sketch_to_screen(cx: &ViewCx<'_>, at: Point2D) -> Option<iced::Point> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let world = state.last_sketch_frame.as_ref()?.lift(at);
        state
            .camera
            .world_to_screen([world.x(), world.y(), world.z()], cx.viewport.bounds())
    }

    /// The field typing into `size` with `text`, where it sits beside its anchor and its width.
    fn size_editor<'a>(
        cx: &ViewCx<'a>,
        size: &LiveSize,
        text: &'a str,
    ) -> (iced::Element<'a, Message>, iced::Vector, f32) {
        let field = icara::inline_text(
            DRAW_SIZE_FIELD,
            text,
            |text| Message::DrawSize(DrawSizeMessage::Text(text)),
            Message::DrawSize(DrawSizeMessage::Submit),
        );
        let unit = Self::units(cx).length.suffix();
        let name = if size.measure == Measure::Diameter {
            "\u{2300}"
        } else {
            size.name
        };
        let editor = icara::value_box_editor(
            name,
            iced::widget::row![
                field,
                iced::widget::text(unit).size(icara::theme::TEXT_SMALL)
            ]
            .spacing(4)
            .align_y(iced::Alignment::Center),
        );
        (
            icara::commit_outside(
                icara::system_keyboard(editor, text),
                Message::DrawSize(DrawSizeMessage::Keep),
                Message::DrawSize(DrawSizeMessage::Cancel),
            ),
            iced::Vector::new(
                -icara::VALUE_BOX_WIDTH / 2.0,
                -icara::VALUE_BOX_HEIGHT / 2.0,
            ),
            icara::VALUE_BOX_WIDTH,
        )
    }

    /// The pill showing size `index`, outlined while typing goes to it, where it sits beside its anchor and its width.
    fn size_pill<'a>(
        &self,
        cx: &ViewCx<'a>,
        index: usize,
        size: &LiveSize,
        target: bool,
    ) -> (iced::Element<'a, Message>, iced::Vector, f32) {
        let label = Self::measure_label(cx, size.measure, size.value);
        let offset = pill_offset(&label);
        #[allow(clippy::cast_possible_truncation)]
        let width = dimension_layout::pill_width(&label) as f32;
        let ready = target && self.draw_size.text.is_none();
        let pill = icara::pill_button(label, Some(Message::DrawSize(DrawSizeMessage::Edit(index))))
            .style(move |_theme, status| {
                let mut style =
                    icara::theme::button_style(status, false, 1.2, icara::theme::RADIUS_MD);
                if ready {
                    style.border.color = icara::theme::ACCENT;
                    style.border.width = 2.0;
                }
                style
            });
        (icara::tooltip(pill, size.name), offset, width)
    }

    /// Where the values of the live sizes measured by `rulers` sit, as the view draws them.
    fn live_size_spots(cx: &ViewCx<'_>, rulers: &[&Ruler]) -> Vec<Point2D> {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return vec![];
        };
        let Some(frame) = &state.last_sketch_frame else {
            return vec![];
        };
        let bounds = cx.viewport.bounds();
        let world_per_px = f64::from(state.camera.world_per_pixel(bounds.height.max(1.0)));
        let covered =
            dimension_layout::covered_on_plane(&state.camera, frame, &state.panel_covers, bounds);
        dimension_layout::ruler_spots(rulers, world_per_px, &covered, state.tool_state.size_side)
    }

    /// The value pills of the shape following the cursor, the one typed into as a field.
    pub(crate) fn draw_size_overlay<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        use iced::widget::container;

        let sizes = Self::live_sizes(cx);
        if sizes.is_empty() {
            return None;
        }
        let rulers: Vec<&Ruler> = sizes.iter().filter_map(|s| s.ruler.as_ref()).collect();
        let mut spots = Self::live_size_spots(cx, &rulers).into_iter();
        let bounds = cx.viewport.bounds();
        let pill_height = icara::density::height(icara::VALUE_BOX_HEIGHT);
        let row = pill_height + ROW_GAP_PX;
        let mut layers = vec![];
        for (i, size) in sizes.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let at = size.ruler.as_ref().map_or_else(
                || {
                    Self::sketch_to_screen(cx, size.origin)
                        .map(|p| iced::Point::new(p.x, row.mul_add(i as f32 + 1.0, p.y)))
                },
                |ruler| Self::dimension_anchor(cx, ruler, spots.next()),
            );
            let Some(at) = at else { continue };
            let target = i == self.draw_size.target;
            let typing = self.draw_size.text.as_deref().filter(|_| target);
            let (content, offset, width) = typing.map_or_else(
                || self.size_pill(cx, i, size, target),
                |text| Self::size_editor(cx, size, text),
            );
            #[allow(clippy::cast_precision_loss)]
            let below = if size.ruler.is_none() {
                (sizes.len() - 1 - i) as f32 * row
            } else {
                0.0
            };
            let left = (at.x + offset.x).min(bounds.width - width).max(0.0);
            let top = (at.y + offset.y)
                .min(bounds.height - pill_height - below)
                .max(0.0);
            layers.push(
                container(icara::shield(content))
                    .padding(iced::Padding {
                        top,
                        left,
                        right: 0.0,
                        bottom: 0.0,
                    })
                    .into(),
            );
        }
        Some(
            iced::widget::stack(layers)
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .into(),
        )
    }

    /// The sizes of the shape following the cursor and what is typed, for the debug driver.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn draw_size_dump(&self, cx: &ViewCx<'_>) -> String {
        let typed = Self::held_sizes(cx);
        let sizes: Vec<String> = Self::live_sizes(cx)
            .iter()
            .zip(typed)
            .map(|(s, typed)| {
                format!(
                    "{}={:.3}{}",
                    s.name,
                    s.value,
                    if typed.is_some() { " typed" } else { "" }
                )
            })
            .collect();
        format!(
            "target={} text={:?} sizes=[{}]",
            self.draw_size.target,
            self.draw_size.text,
            sizes.join(", ")
        )
    }
}

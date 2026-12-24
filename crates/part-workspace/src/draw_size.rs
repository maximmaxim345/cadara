//! The sizes of the shape a drawing tool draws: their value pills and typing into them.

use crate::dimension::pill_offset;
use crate::numbers::{Field, Unit};
use crate::{Message, PartWorkspace, ViewCx};
use icara::focus::Direction;
use modeling_module::operation::sketch::Point2D;
use modeling_workspace::viewport::dimension_layout;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::ruler::Measure;
use modeling_workspace::viewport::sketch_mode::{self, size_names, LiveSize};
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_floor::{self, ValueRoom, STACK_GAP_PX};

/// The text field of the size being typed into.
const DRAW_SIZE_FIELD: &str = "draw-size";
/// Width of the field typing into a value of the joined pill.
const JOINED_FIELD_WIDTH: f32 = 56.0;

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

/// The layers of the sizes of a shape being drawn: their pills and, while one is typed into, its field.
type SizeLayers<'a> = (
    Vec<iced::Element<'a, Message>>,
    Option<iced::Element<'a, Message>>,
);

fn focus_field() -> iced::Task<Message> {
    let id = iced::widget::Id::new(DRAW_SIZE_FIELD);
    icara::system_keyboard::focus(id.clone()).chain(iced::widget::operation::move_cursor_to_end(id))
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
            .map_or_default(|s| s.tools.tool_state.sizes.clone())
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
                let unit = size.measure.map_or(Unit::Count, |_| Unit::Millimeter);
                let text = Self::value_text(cx, unit, size.value);
                self.set_draw_size_text(cx, text);
                let id = iced::widget::Id::new(DRAW_SIZE_FIELD);
                return icara::system_keyboard::focus(id.clone())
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
        let field = Self::size_field(cx, self.draw_size.target);
        let value =
            (!text.trim().is_empty()).then(|| self.parse_field(cx, field, &text).unwrap_or(0.0));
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
        self.evaluate_field(cx, Self::size_field(cx, self.draw_size.target), text)
            .err()
    }

    /// The field that reads text typed into size `index`: a side count for a count, else a length.
    fn size_field(cx: &ViewCx<'_>, index: usize) -> Field {
        if Self::live_sizes(cx)
            .get(index)
            .is_some_and(|size| size.measure.is_none())
        {
            Field::PolygonSides
        } else {
            Field::DrawSize
        }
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
                    sketch_mode::type_size(tool, &mut s.tools.tool_state, index, value, &sketch)
                {
                    s.tools.sketch_cursor = Some(at);
                }
            });
    }

    /// Tab while a shape follows the cursor: keeps what was typed and moves typing to the next size,
    /// Shift+Tab to the one before, staying on the first.
    pub(crate) fn tab_draw_size(
        &mut self,
        cx: &ViewCx<'_>,
        direction: Direction,
    ) -> Option<iced::Task<Message>> {
        let count = Self::live_sizes(cx).len();
        if count == 0 {
            return None;
        }
        self.draw_size.target = match direction {
            Direction::Forward => (self.draw_size.target + 1) % count,
            Direction::Back if self.draw_size.target == 0 => return Some(iced::Task::none()),
            Direction::Back => self.draw_size.target - 1,
        };
        Some(if self.draw_size.text.take().is_some() {
            crate::value_box::unfocus()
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
            .map_or_default(|s| s.tools.tool_state.typed)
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
                if let Some(out) =
                    sketch_mode::place_at_cursor(tool, &mut s.tools.tool_state, &sketch)
                {
                    if out.finished {
                        s.outbox.replace(ViewRequest::ToolDone);
                    }
                    for change in out.changes {
                        s.outbox.push(ViewRequest::SketchChange(step_id, change));
                    }
                }
                s.follow_typed_placement(step_id, &sketch);
            });
        self.draw_size = DrawSize::default();
        Some(crate::value_box::unfocus())
    }

    pub(crate) fn draw_size_text(&self) -> Option<String> {
        self.draw_size.text.clone()
    }

    /// Ends typing once no shape follows the cursor or a click placed one.
    pub(crate) fn sync_draw_size(&mut self, cx: &ViewCx<'_>, placed: bool) {
        if placed || Self::live_sizes(cx).is_empty() {
            self.draw_size = DrawSize::default();
        }
    }

    /// Where the view shows the sketch point `at`.
    pub(crate) fn sketch_to_screen(cx: &ViewCx<'_>, at: Point2D) -> Option<iced::Point> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let world = state.view.last_sketch_frame.as_ref()?.lift(at);
        state
            .view
            .camera
            .world_to_screen([world.x(), world.y(), world.z()], cx.viewport.bounds())
    }

    /// The box typing `text` into `size`.
    fn size_editor<'a>(
        cx: &ViewCx<'a>,
        size: &LiveSize,
        text: &'a str,
    ) -> icara::ValueBox<'a, Message> {
        let unit = size.measure.map_or("", |_| Self::units(cx).length.suffix());
        let name = if size.measure == Some(Measure::Diameter) {
            "\u{2300}"
        } else {
            size.name
        };
        icara::ValueBox::typing(
            name,
            DRAW_SIZE_FIELD,
            text,
            unit,
            |text| Message::DrawSize(DrawSizeMessage::Text(text)),
            Message::DrawSize(DrawSizeMessage::Submit),
            Message::DrawSize(DrawSizeMessage::Cancel),
        )
        .on_outside(Message::DrawSize(DrawSizeMessage::Keep))
        .keyboard_on_box()
    }

    /// The text of the pill showing `size`.
    fn size_label(cx: &ViewCx<'_>, size: &LiveSize) -> String {
        size.measure.map_or_else(
            || {
                format!(
                    "{} {}",
                    size.name,
                    Self::value_text(cx, Unit::Count, size.value)
                )
            },
            |measure| Self::measure_label(cx, measure, size.value),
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
        let label = Self::size_label(cx, size);
        let offset = iced::Vector::new(
            pill_offset(&label).x,
            -icara::density::height(icara::VALUE_BOX_HEIGHT) / 2.0,
        );
        let width = crate::dimension::drawn_pill_width(&label);
        let ready = target && self.draw_size.text.is_none();
        let text_size = icara::theme::TEXT_BODY;
        let pill = icara::button(
            iced::widget::text(label)
                .size(text_size)
                .wrapping(iced::widget::text::Wrapping::None),
        )
        .padding([
            icara::density::padding(4.0, icara::density::line(text_size)),
            10.0,
        ])
        .on_press(Message::DrawSize(DrawSizeMessage::Edit(index)))
        .style(move |_theme, status| {
            let mut style = icara::theme::button_style(status, false, 1.2, icara::theme::RADIUS_MD);
            if ready {
                style.border.color = icara::theme::ACCENT;
                style.border.width = 2.0;
            }
            style
        });
        (icara::tooltip(pill, size.name), offset, width)
    }

    /// Where the values of the live `sizes` with a ruler show, as the view draws their lines.
    fn live_size_spots(cx: &ViewCx<'_>, sizes: &[LiveSize]) -> Vec<Point2D> {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return vec![];
        };
        let Some(frame) = &state.view.last_sketch_frame else {
            return vec![];
        };
        value_floor::live_spots(
            sizes,
            &Self::covered_with_values(cx),
            &state,
            (&state.view.camera, frame, cx.viewport.bounds()),
        )
    }

    /// The value pills of the shape following the cursor, the one typed into as a field.
    pub(crate) fn draw_size_overlay<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let sizes = Self::live_sizes(cx);
        if sizes.is_empty() {
            return None;
        }
        let bounds = cx.viewport.bounds();
        let world_per_px = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| f64::from(s.view.camera.world_per_pixel(bounds.height.max(1.0))))?;
        let (pills, field) = if dimension_layout::joined(&sizes, world_per_px) {
            self.joined_size_layer(cx, &sizes, world_per_px)?
        } else {
            self.size_layers(cx, &sizes)
        };
        let fill = |layers: Vec<iced::Element<'a, Message>>| -> iced::Element<'a, Message> {
            iced::widget::stack(layers)
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .into()
        };
        // A layer of its own for the field, so it keeps the focus, the caret and the system
        // keyboard when the joined pill splits or typing moves on to the next size.
        Some(fill(std::iter::once(fill(pills)).chain(field).collect()))
    }

    /// Where the pill of each of `sizes` is anchored in the window: beside its ruler, else in a
    /// column under the shape's origin, or on top of the size before it while a finger draws.
    /// Then also whether the pills have no room on top of each other and go side by side.
    fn size_anchors(cx: &ViewCx<'_>, sizes: &[LiveSize]) -> (Vec<Option<iced::Point>>, bool) {
        let mut spots = Self::live_size_spots(cx, sizes).into_iter();
        let height = icara::density::height(icara::VALUE_BOX_HEIGHT);
        let row = height + STACK_GAP_PX;
        let room = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .filter(|state| state.tools.touch_lift.is_some())
            .map(|state| ValueRoom::of(&state, cx.viewport.bounds()));
        #[allow(clippy::cast_precision_loss, reason = "a shape has at most two sizes")]
        let stacked = Self::stacked_sizes(sizes) as f32 * row;
        let stack = |room: &ValueRoom, p: iced::Point| {
            let pill = value_floor::centered(dimension_layout::DEFAULT_PILL_PX, f64::from(height));
            room.stack(pill + iced::Vector::new(p.x, p.y), stacked)
        };
        let mut beside = false;
        let mut below: Option<iced::Point> = None;
        let anchors = sizes
            .iter()
            .enumerate()
            .map(|(i, size)| {
                let origin = || Self::sketch_to_screen(cx, size.origin);
                #[allow(clippy::cast_precision_loss, reason = "a shape has at most two sizes")]
                let at = match (&size.ruler, &room, below) {
                    (Some(ruler), room, _) => {
                        let at = Self::dimension_anchor(cx, ruler, spots.next());
                        if let (Some(room), Some(at)) = (room, at) {
                            beside = !stack(room, at).fits;
                        }
                        at
                    }
                    (None, Some(_), Some(below)) if beside => Some(below),
                    (None, Some(_), Some(below)) => Some(below - iced::Vector::new(0.0, row)),
                    (None, Some(room), None) => origin().map(|p| {
                        let placed = stack(room, p - iced::Vector::new(0.0, row));
                        beside = !placed.fits;
                        iced::Point::new(p.x, placed.top + height / 2.0)
                    }),
                    (None, None, _) => {
                        origin().map(|p| iced::Point::new(p.x, row.mul_add(i as f32 + 1.0, p.y)))
                    }
                };
                below = at;
                at
            })
            .collect();
        (anchors, beside)
    }

    /// How many of `sizes` have no ruler of their own and stack on the first one.
    fn stacked_sizes(sizes: &[LiveSize]) -> usize {
        sizes.iter().skip(1).filter(|s| s.ruler.is_none()).count()
    }

    /// One pill per size, each beside its ruler.
    fn size_layers<'a>(&'a self, cx: &ViewCx<'a>, sizes: &[LiveSize]) -> SizeLayers<'a> {
        let pill_height = icara::density::height(icara::VALUE_BOX_HEIGHT);
        let row = pill_height + STACK_GAP_PX;
        let view_width = cx.viewport.bounds().width;
        let finger = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|state| state.tools.touch_lift.is_some());
        // A stack already lies clear of the bar, lifting its values one by one would tear it apart.
        let bar_shown = self.bar_shown(cx) && !(finger && Self::stacked_sizes(sizes) > 0);
        let (anchors, beside) = Self::size_anchors(cx, sizes);
        let mut last: Option<(f32, f32)> = None;
        let mut pills = vec![];
        let mut field = None;
        for (i, (size, at)) in sizes.iter().zip(anchors).enumerate() {
            let Some(at) = at else { continue };
            let target = i == self.draw_size.target;
            let typing = self.draw_size.text.as_deref().filter(|_| target);
            let (content, offset, width) = typing.map_or_else(
                || self.size_pill(cx, i, size, target),
                |text| {
                    let editor = Self::size_editor(cx, size, text);
                    let width = editor.width();
                    (
                        editor.into(),
                        iced::Vector::new(-width / 2.0, -icara::VALUE_BOX_HEIGHT / 2.0),
                        width,
                    )
                },
            );
            let mut top_left = at + offset;
            if let (true, Some((left, right))) = (beside, last) {
                let before = left - STACK_GAP_PX - width;
                top_left.x = if before < 0.0 {
                    right + STACK_GAP_PX
                } else {
                    before
                };
            }
            let left = top_left.x.min(view_width - width).max(0.0);
            last = Some((left, left + width));
            #[allow(clippy::cast_precision_loss)]
            let below = if size.ruler.is_none() && !finger {
                (sizes.len() - 1 - i) as f32 * row
            } else {
                0.0
            };
            let layer = crate::dimension::inside_view(
                cx,
                icara::shield(content),
                top_left,
                width,
                pill_height + below,
                bar_shown,
            );
            if typing.is_some() {
                field = Some(layer);
                // Keeps the place of the other pill, so a press on it survives the end of typing.
                pills.push(iced::widget::Space::new().into());
            } else {
                pills.push(layer);
            }
        }
        (pills, field)
    }

    /// Where the value pills of the shape following the cursor lie in the window.
    pub(crate) fn live_size_boxes(&self, cx: &ViewCx<'_>) -> Vec<iced::Rectangle> {
        let sizes = Self::live_sizes(cx);
        let Some(state) = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .filter(|_| !sizes.is_empty())
        else {
            return vec![];
        };
        let bounds = cx.viewport.bounds();
        let world_per_px = f64::from(state.view.camera.world_per_pixel(bounds.height.max(1.0)));
        let height = icara::density::height(icara::VALUE_BOX_HEIGHT);
        if dimension_layout::joined(&sizes, world_per_px) {
            return self
                .joined_place(cx, &sizes, world_per_px)
                .map(|(center, width, _)| {
                    iced::Rectangle::new(
                        center - iced::Vector::new(width / 2.0, height / 2.0),
                        iced::Size::new(width, height),
                    )
                })
                .into_iter()
                .collect();
        }
        sizes
            .iter()
            .zip(Self::size_anchors(cx, &sizes).0)
            .filter_map(|(size, at)| {
                let label = Self::size_label(cx, size);
                Some(iced::Rectangle::new(
                    at? + iced::Vector::new(pill_offset(&label).x, -height / 2.0),
                    iced::Size::new(crate::dimension::drawn_pill_width(&label), height),
                ))
            })
            .collect()
    }

    /// Where the joined pill of `sizes` centers in the window, clear of the panels and the
    /// dimension values where a spot allows, its width and the numbers it shows.
    fn joined_place(
        &self,
        cx: &ViewCx<'_>,
        sizes: &[LiveSize],
        world_per_px: f64,
    ) -> Option<(iced::Point, f32, Vec<String>)> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let first = sizes.first()?.origin;
        let corner = state.tools.tool_state.cursor.map_or(first, |c| c.pos);
        let numbers: Vec<String> = sizes
            .iter()
            .map(|s| Self::value_text(cx, Unit::Millimeter, s.value))
            .collect();
        let unit = Self::units(cx).length.suffix();
        let label = format!("{} x {} {unit}", numbers.first()?, numbers.get(1)?);
        #[allow(clippy::cast_possible_truncation)]
        let width = (dimension_layout::pill_width(&label)
            + self
                .draw_size
                .text
                .as_ref()
                .map_or(0.0, |_| f64::from(JOINED_FIELD_WIDTH))) as f32;
        let spot = dimension_layout::joined_spot(
            first,
            corner,
            world_per_px,
            (
                f64::from(width),
                dimension_layout::pill_height_px(state.inbox.touch_density),
            ),
            &Self::covered_with_values(cx),
        );
        Some((Self::sketch_to_screen(cx, spot)?, width, numbers))
    }

    /// Both sizes of a rectangle too small for its own pills in one pill beside its first point.
    fn joined_size_layer<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        sizes: &[LiveSize],
        world_per_px: f64,
    ) -> Option<SizeLayers<'a>> {
        let (center, width, numbers) = self.joined_place(cx, sizes, world_per_px)?;
        let unit = Self::units(cx).length.suffix();
        let typing = self.draw_size.text.as_deref();
        let target = self.draw_size.target;
        let value = |i: usize| -> iced::Element<'a, Message> {
            icara::joined_value(
                numbers[i].clone(),
                i == target && typing.is_none(),
                Message::DrawSize(DrawSizeMessage::Edit(i)),
            )
        };
        let small = |text: &'static str| iced::widget::text(text).size(icara::theme::TEXT_SMALL);
        let content = typing.map_or_else(
            || {
                let pill =
                    icara::joined_pill([value(0), small("x").into(), value(1), small(unit).into()]);
                icara::tooltip(pill, "Width x Height")
            },
            |text| {
                let other = |parts: [iced::Element<'a, Message>; 2]| {
                    iced::widget::Row::with_children(parts)
                        .spacing(2)
                        .align_y(iced::Alignment::Center)
                };
                let none = iced::widget::Row::new;
                let (before, after) = if target == 0 {
                    (none(), other([small("x").into(), value(1)]))
                } else {
                    (other([value(0), small("x").into()]), none())
                };
                Self::size_editor(cx, &sizes[target], text)
                    .around(before, after, width)
                    .into()
            },
        );
        let pill_height = icara::density::height(icara::VALUE_BOX_HEIGHT);
        let top_left = center - iced::Vector::new(width / 2.0, pill_height / 2.0);
        let layer = crate::dimension::inside_view(
            cx,
            icara::shield(content),
            top_left,
            width,
            pill_height,
            self.bar_shown(cx),
        );
        Some(if typing.is_some() {
            (vec![], Some(layer))
        } else {
            (vec![layer], None)
        })
    }

    /// The sizes of the shape following the cursor and what is typed, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn draw_size_dump(&self, cx: &ViewCx<'_>) -> String {
        let typed = Self::held_sizes(cx);
        let live = Self::live_sizes(cx);
        let bounds = cx.viewport.bounds();
        let joined = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| {
                let world_per_px = s.view.camera.world_per_pixel(bounds.height.max(1.0));
                dimension_layout::joined(&live, f64::from(world_per_px))
            });
        let sizes: Vec<String> = live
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
            "target={} text={:?} sizes=[{}] joined={joined}",
            self.draw_size.target,
            self.draw_size.text,
            sizes.join(", ")
        )
    }
}

//! The sizes of the shape a drawing tool draws: their value pills and typing into them.

use crate::dimension::pill_offset;
use crate::numbers::{Field, Unit};
use crate::{Message, PartWorkspace, ViewCx};
use modeling_module::operation::sketch::Point2D;
use modeling_workspace::viewport::dimension_layout;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::ruler::{Measure, Ruler};
use modeling_workspace::viewport::sketch_mode::{self, size_names, LiveSize};
use modeling_workspace::viewport::state::ModelingViewportState;

/// The text field of the size being typed into.
const DRAW_SIZE_FIELD: &str = "draw-size";
/// Space between the stacked values of a shape without area, which sit one row each below its first point.
const ROW_GAP_PX: f32 = 2.0;
/// How far from its first point the next corner of a small shape lands, which the sizes parked
/// for a finger keep clear of.
const NEXT_CORNER_PX: f32 = 100.0;
/// Gap between the parked sizes and the suggestion bar or the sketch's chip.
const PARKED_GAP_PX: f32 = 8.0;
/// How close above or below the parked sizes a first point still counts as level with them.
const LEVEL_PX: f32 = 12.0;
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
    /// The sizes wait parked for a finger, set while no finger is on the window.
    waiting: bool,
    /// Where they sit, `None` while an open popover leaves no room for them.
    row: Option<ParkedRow>,
}

/// The places of the parked sizes, in the order they are tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParkedPlace {
    /// The left end of the suggestion bar.
    Left,
    /// Its right end.
    Right,
    /// Under the sketch's chip and what shows below it.
    UnderChip,
}

/// Where the parked sizes sit and what that was chosen for.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ParkedRow {
    first: Point2D,
    view: iced::Size,
    under_chip: f32,
    place: ParkedPlace,
    at: iced::Point,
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

    /// Tab while a shape follows the cursor: keeps what was typed and moves typing to the next size.
    pub(crate) fn tab_draw_size(&mut self, cx: &ViewCx<'_>) -> Option<iced::Task<Message>> {
        let count = Self::live_sizes(cx).len();
        if count == 0 {
            return None;
        }
        self.draw_size.target = (self.draw_size.target + 1) % count;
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
        if !icara::pointer::touching() {
            let sizes = Self::live_sizes(cx);
            self.draw_size.waiting = !sizes.is_empty() && self.parked(cx, &sizes);
            self.draw_size.row = self
                .draw_size
                .waiting
                .then(|| self.parked_row(cx, &sizes))
                .flatten();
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

    /// The field typing into `size` with `text`, where it sits beside its anchor and its width.
    fn size_editor<'a>(
        cx: &ViewCx<'a>,
        size: &LiveSize,
        text: &'a str,
    ) -> (iced::Element<'a, Message>, iced::Vector, f32) {
        let unit = size.measure.map_or("", |_| Self::units(cx).length.suffix());
        let name = if size.measure == Some(Measure::Diameter) {
            "\u{2300}"
        } else {
            size.name
        };
        let editor = icara::ValueBox::typing(
            name,
            DRAW_SIZE_FIELD,
            text,
            unit,
            |text| Message::DrawSize(DrawSizeMessage::Text(text)),
            Message::DrawSize(DrawSizeMessage::Submit),
            Message::DrawSize(DrawSizeMessage::Cancel),
        )
        .on_outside(Message::DrawSize(DrawSizeMessage::Keep))
        .keyboard_on_box();
        let width = editor.width();
        (
            editor.into(),
            iced::Vector::new(-width / 2.0, -icara::VALUE_BOX_HEIGHT / 2.0),
            width,
        )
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
        (
            self.pill(index, size.name, label, target, None),
            offset,
            width,
        )
    }

    /// The pill of size `index` called `name`, reading `label`, `width` wide or as wide as that.
    fn pill<'a>(
        &self,
        index: usize,
        name: &'static str,
        label: String,
        target: bool,
        width: Option<f32>,
    ) -> iced::Element<'a, Message> {
        let ready = target && self.draw_size.text.is_none();
        let text_size = icara::theme::TEXT_BODY;
        let label = iced::widget::text(label)
            .size(text_size)
            .wrapping(iced::widget::text::Wrapping::None);
        let pill = icara::button(match width {
            Some(width) => iced::widget::container(label).center_x(width - 20.0),
            None => iced::widget::container(label),
        })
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
        icara::tooltip(pill, name)
    }

    /// Where the values of the live sizes measured by `rulers` sit, as the view draws them.
    fn live_size_spots(cx: &ViewCx<'_>, rulers: &[&Ruler]) -> Vec<Point2D> {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return vec![];
        };
        if state.view.last_sketch_frame.is_none() {
            return vec![];
        }
        let bounds = cx.viewport.bounds();
        let world_per_px = f64::from(state.view.camera.world_per_pixel(bounds.height.max(1.0)));
        dimension_layout::ruler_spots(
            rulers,
            world_per_px,
            dimension_layout::pill_height_px(state.inbox.touch_density),
            &Self::covered_with_values(cx),
            state.tools.tool_state.size_side,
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
        let layers = if self.parked(cx, &sizes) {
            self.parked_size_layers(cx, &sizes)
        } else if dimension_layout::joined(&sizes, world_per_px) {
            self.joined_size_layer(cx, &sizes, world_per_px)
                .into_iter()
                .collect()
        } else {
            self.size_layers(cx, &sizes)
        };
        Some(
            iced::widget::stack(layers)
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .into(),
        )
    }

    /// Whether a finger placed the first point and lifted, so no shape follows it yet and a value
    /// beside that point would lie where the next corner goes. Typing a parked size changes nothing.
    fn parked(&self, cx: &ViewCx<'_>, sizes: &[LiveSize]) -> bool {
        let drawing = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.tools.touch_lift.is_some());
        let held = Self::held_sizes(cx);
        icara::pointer::last_kind() == icara::pointer::Kind::Touch
            && !drawing
            && sizes.iter().enumerate().all(|(i, size)| {
                size.measure.is_none()
                    || size.value <= 1e-9
                    || (self.draw_size.waiting && held.get(i).is_some_and(Option::is_some))
            })
    }

    /// The width of each parked size, the same while it is typed into as while it waits, so
    /// typing into one never moves the next.
    fn parked_widths(cx: &ViewCx<'_>, sizes: &[LiveSize]) -> Vec<f32> {
        sizes
            .iter()
            .map(|size| Self::size_editor(cx, size, "00").2)
            .collect()
    }

    /// The places the row of parked sizes fits, in the order they are tried. Where the sketch
    /// shows no chip these are the ends of the suggestion bar.
    fn parked_places(cx: &ViewCx<'_>, sizes: &[LiveSize]) -> Vec<(ParkedPlace, iced::Rectangle)> {
        let bounds = cx.viewport.bounds();
        let layout = Self::dialog_layout(cx);
        let margin = workspace_kit::view_frame::FLOAT_MARGIN;
        let bar = workspace_kit::view_frame::suggestion_bar_cover(
            cx.viewport,
            &layout,
            Some(cx.shared.dialog_height),
        );
        let in_view = |part: iced::Rectangle| iced::Rectangle {
            x: part.x * bounds.width,
            y: part.y * bounds.height,
            width: part.width * bounds.width,
            height: part.height * bounds.height,
        };
        let bar = in_view(bar);
        let size = iced::Size::new(
            Self::parked_widths(cx, sizes)
                .iter()
                .fold(-ROW_GAP_PX, |sum, width| sum + width + ROW_GAP_PX),
            icara::density::height(icara::VALUE_BOX_HEIGHT),
        );
        let row_at = |x: f32, y: f32| iced::Rectangle::new(iced::Point::new(x, y), size);
        let on_bar = bar.y - size.height - PARKED_GAP_PX;
        let right_edge = (bar.x + bar.width).min(bounds.width - margin);
        let ends = [
            (ParkedPlace::Left, row_at(bar.x.max(margin), on_bar)),
            (ParkedPlace::Right, row_at(right_edge - size.width, on_bar)),
        ];
        let Some(chip) = layout.chip else {
            return ends.into();
        };
        let taken = layout.safe_area.top + chip.y + cx.shared.dialog_height + cx.layout.under_chip;
        let below = row_at(layout.safe_area.left + chip.x, taken + PARKED_GAP_PX);
        // Between the floating buttons the bar leaves the space beside it free.
        let beside =
            layout.bar_between && below.x + below.width <= (bounds.width - layout.bar.width) / 2.0;
        let end = if beside {
            bounds.height - layout.safe_area.bottom - layout.bottom
        } else {
            bar.y
        };
        let covers = workspace_kit::view_frame::covers(cx.viewport, &layout, 0.0);
        let free = |row: &iced::Rectangle| {
            row.y >= taken && !covers.iter().any(|cover| row.intersects(&in_view(*cover)))
        };
        let mut places: Vec<_> = ends.into_iter().filter(|(_, row)| free(row)).collect();
        if below.y + below.height <= end {
            places.push((ParkedPlace::UnderChip, below));
        }
        // A window too low for every place keeps the row, a popover covering them all hides it.
        if places.is_empty() && cx.layout.under_chip <= 0.0 {
            places.push(ends[0]);
        }
        places
    }

    /// Where the parked sizes sit, kept while the first point, the window and what shows under
    /// the sketch's chip stay the same.
    fn parked_row(&self, cx: &ViewCx<'_>, sizes: &[LiveSize]) -> Option<ParkedRow> {
        let first = sizes.first()?.origin;
        let point = Self::sketch_to_screen(cx, first)?;
        let view = cx.viewport.bounds().size();
        let under_chip = cx.layout.under_chip;
        let chipped = cx.layout.chip.is_some();
        // A shape grows sideways from its first point while its width is typed.
        let clearance = |row: &iced::Rectangle| {
            let level = point.y > row.y - LEVEL_PX && point.y < row.y + row.height + LEVEL_PX;
            if chipped && level {
                0.0
            } else {
                row.distance(point)
            }
        };
        let places = Self::parked_places(cx, sizes);
        let kept = self
            .draw_size
            .row
            .filter(|row| (row.first, row.view, row.under_chip) == (first, view, under_chip))
            .and_then(|row| places.iter().find(|(place, _)| *place == row.place));
        let clear = |(_, row): &&(ParkedPlace, iced::Rectangle)| clearance(row) >= NEXT_CORNER_PX;
        let (place, row) = kept.or_else(|| places.iter().find(clear)).or_else(|| {
            places
                .iter()
                .max_by(|(_, a), (_, b)| clearance(a).total_cmp(&clearance(b)))
        })?;
        Some(ParkedRow {
            first,
            view,
            under_chip,
            place: *place,
            at: row.position(),
        })
    }

    /// The sizes in a row where they keep clear of the first point, the one typed into last so it
    /// draws over the next one when its text grows.
    fn parked_size_layers<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        sizes: &[LiveSize],
    ) -> Vec<iced::Element<'a, Message>> {
        let held = self
            .draw_size
            .row
            .filter(|row| icara::pointer::touching() && row.first == sizes[0].origin);
        let Some(row) = held.or_else(|| self.parked_row(cx, sizes)) else {
            return vec![];
        };
        let height = icara::density::height(icara::VALUE_BOX_HEIGHT);
        let bar_shown = row.place != ParkedPlace::UnderChip && self.bar_shown(cx);
        let mut pills = vec![];
        let mut field = None;
        let mut x = 0.0;
        for ((i, size), slot) in sizes.iter().enumerate().zip(Self::parked_widths(cx, sizes)) {
            let target = i == self.draw_size.target;
            let at = |y: f32| row.at + iced::Vector::new(x, y);
            if let Some(text) = self.draw_size.text.as_deref().filter(|_| target) {
                let (editor, _, width) = Self::size_editor(cx, size, text);
                let y = (height - icara::VALUE_BOX_HEIGHT) / 2.0;
                field = Some(crate::dimension::inside_view(
                    cx,
                    icara::shield(editor),
                    at(y),
                    width,
                    height - y,
                    bar_shown,
                ));
                // Keeps the places of the pills after it.
                pills.push(iced::widget::Space::new().into());
            } else {
                let value = Self::size_label(cx, size);
                let named = format!("{} {value}", size.name);
                let label = if size.measure == Some(Measure::Length)
                    && crate::dimension::drawn_pill_width(&named) <= slot
                {
                    named
                } else {
                    value
                };
                pills.push(crate::dimension::inside_view(
                    cx,
                    icara::shield(self.pill(i, size.name, label, target, Some(slot))),
                    at(0.0),
                    slot,
                    height,
                    bar_shown,
                ));
            }
            x += slot + ROW_GAP_PX;
        }
        pills.extend(field);
        pills
    }

    /// One pill per size, each beside its ruler.
    fn size_layers<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        sizes: &[LiveSize],
    ) -> Vec<iced::Element<'a, Message>> {
        let rulers: Vec<&Ruler> = sizes.iter().filter_map(|s| s.ruler.as_ref()).collect();
        let mut spots = Self::live_size_spots(cx, &rulers).into_iter();
        let pill_height = icara::density::height(icara::VALUE_BOX_HEIGHT);
        let row = pill_height + ROW_GAP_PX;
        let bar_shown = self.bar_shown(cx);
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
            layers.push(crate::dimension::inside_view(
                cx,
                icara::shield(content),
                at + offset,
                width,
                pill_height + below,
                bar_shown,
            ));
        }
        layers
    }

    /// Both sizes of a rectangle too small for its own pills in one pill beside its first point.
    fn joined_size_layer<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        sizes: &[LiveSize],
        world_per_px: f64,
    ) -> Option<iced::Element<'a, Message>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let frame = state.view.last_sketch_frame.as_ref()?;
        let first = sizes.first()?.origin;
        let corner = state.tools.tool_state.cursor.map_or(first, |c| c.pos);
        let numbers: Vec<String> = sizes
            .iter()
            .map(|s| Self::value_text(cx, Unit::Millimeter, s.value))
            .collect();
        let unit = Self::units(cx).length.suffix();
        let typing = self.draw_size.text.as_deref();
        let label = format!("{} x {} {unit}", numbers[0], numbers[1]);
        #[allow(clippy::cast_possible_truncation)]
        let width = (dimension_layout::pill_width(&label)
            + typing.map_or(0.0, |_| f64::from(JOINED_FIELD_WIDTH))) as f32;
        let bounds = cx.viewport.bounds();
        let covered = dimension_layout::covered_on_plane(
            &state.view.camera,
            frame,
            &state.inbox.panel_covers,
            bounds,
        );
        let spot = dimension_layout::joined_spot(
            first,
            corner,
            world_per_px,
            (
                f64::from(width),
                dimension_layout::pill_height_px(state.inbox.touch_density),
            ),
            &covered,
        );
        let center = Self::sketch_to_screen(cx, spot)?;
        let part = |i: usize| -> iced::Element<'a, Message> {
            let target = i == self.draw_size.target;
            typing.filter(|_| target).map_or_else(
                || {
                    icara::joined_value(
                        numbers[i].clone(),
                        target && typing.is_none(),
                        Message::DrawSize(DrawSizeMessage::Edit(i)),
                    )
                },
                |text| {
                    icara::system_keyboard(
                        icara::inline_text(
                            DRAW_SIZE_FIELD,
                            text,
                            |text| Message::DrawSize(DrawSizeMessage::Text(text)),
                            Message::DrawSize(DrawSizeMessage::Submit),
                        )
                        .width(JOINED_FIELD_WIDTH),
                        text,
                    )
                },
            )
        };
        let pill = icara::joined_pill([
            part(0),
            iced::widget::text("x")
                .size(icara::theme::TEXT_SMALL)
                .into(),
            part(1),
            iced::widget::text(unit)
                .size(icara::theme::TEXT_SMALL)
                .into(),
        ]);
        let pill = icara::tooltip(pill, "Width x Height");
        let content = if typing.is_some() {
            icara::commit_outside(
                pill,
                Message::DrawSize(DrawSizeMessage::Keep),
                Message::DrawSize(DrawSizeMessage::Cancel),
            )
        } else {
            pill
        };
        let pill_height = icara::density::height(icara::VALUE_BOX_HEIGHT);
        let top_left = center - iced::Vector::new(width / 2.0, pill_height / 2.0);
        Some(crate::dimension::inside_view(
            cx,
            icara::shield(content),
            top_left,
            width,
            pill_height,
            self.bar_shown(cx),
        ))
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

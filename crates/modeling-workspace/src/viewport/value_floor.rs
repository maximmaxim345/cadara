//! Values that would lie under the suggestion bar sit on top of it, and their lines run to them
//! there.

use iced::Rectangle;
use modeling_module::operation::sketch::{Point2D, ResolvedFrame};

use super::camera::Camera;
use super::dimension_layout;
use super::picking::screen_ray;
use super::ruler::{Measure, Ruler};
use super::sketch_mode::{cursor_on_plane, LiveSize};
use super::state::ModelingViewportState;

/// Pixels between values stacked on each other.
pub const STACK_GAP_PX: f32 = 2.0;

/// The view a sketch shows in: its camera, the sketch's frame and the view's bounds.
pub type View<'a> = (&'a Camera, &'a ResolvedFrame, Rectangle);

/// What values keep clear of at the top and bottom of the view, in window pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ValueRoom {
    /// The suggestion bar while it shows.
    pub bar: Option<Rectangle>,
    /// The lower edge of the header.
    pub ceiling: f32,
}

/// Where a value with others on top of it goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stack {
    /// The top of the value, the lowest of the stack.
    pub top: f32,
    /// Whether the others have room on top of it. Without it they go beside it.
    pub fits: bool,
}

impl ValueRoom {
    /// The room the application left for values in the view in `bounds`.
    #[must_use]
    pub fn of(state: &ModelingViewportState, bounds: Rectangle) -> Self {
        Self {
            bar: state.inbox.value_floor.map(|bar| Rectangle {
                x: bar.x.mul_add(bounds.width, bounds.x),
                y: bar.y.mul_add(bounds.height, bounds.y),
                width: bar.width * bounds.width,
                height: bar.height * bounds.height,
            }),
            ceiling: state.inbox.value_ceiling.mul_add(bounds.height, bounds.y),
        }
    }

    /// Where a value in the box `pill` goes, on top of the suggestion bar where it would reach
    /// under it. With `stacked` pixels of other values on top of it, the whole stack stays
    /// below the header where the room down to the bar allows.
    #[must_use]
    pub fn stack(&self, pill: Rectangle, stacked: f32) -> Stack {
        let on_bar = |y: f32| {
            self.bar.map_or(y, |bar| {
                top_above(iced::Point::new(pill.x, y), pill.width, pill.height, bar)
            })
        };
        let lifted = on_bar(pill.y);
        if stacked <= 0.0 {
            return Stack {
                top: lifted,
                fits: true,
            };
        }
        let below_header = lifted.max(self.ceiling + stacked);
        let top = on_bar(below_header);
        // Less than half a pixel is rounding of a value placed here before.
        if below_header - top < 0.5 {
            Stack { top, fits: true }
        } else {
            Stack {
                top: lifted.max(self.ceiling.min(top)),
                fits: false,
            }
        }
    }
}

/// The top of a value pill at `top_left`, `width` by `height` pixels, moved up onto the
/// suggestion bar `bar` where it would reach under it.
#[must_use]
pub fn top_above(top_left: iced::Point, width: f32, height: f32, bar: Rectangle) -> f32 {
    let under =
        top_left.y + height > bar.y && top_left.x < bar.x + bar.width && top_left.x + width > bar.x;
    if under {
        (bar.y - height).max(0.0)
    } else {
        top_left.y
    }
}

/// A pill of `width` by `height` pixels centered on the spot of its value.
#[must_use]
pub fn centered(width: f64, height: f64) -> Rectangle {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "pill sizes are small pixel counts"
    )]
    let (width, height) = (width as f32, height as f32);
    Rectangle {
        x: -width / 2.0,
        y: -height / 2.0,
        width,
        height,
    }
}

/// Where the value of `ruler` placed at `at` shows, in the box `pill` around that spot with
/// `stacked` pixels of other values on top of it.
///
/// An angle keeps its spot: that only gives its arc's radius, and the value sits on the arc.
#[must_use]
pub fn shown_at(
    ruler: &Ruler,
    at: Point2D,
    (pill, stacked): (Rectangle, f32),
    room: &ValueRoom,
    (camera, frame, bounds): View<'_>,
) -> Point2D {
    if ruler.measure == Measure::Angle {
        return at;
    }
    let point = frame.lift(at);
    let Some(center) = camera.world_to_screen([point.x(), point.y(), point.z()], bounds) else {
        return at;
    };
    let placed = pill + iced::Vector::new(center.x, center.y);
    let top = room.stack(placed, stacked).top;
    if (top - placed.y).abs() < f32::EPSILON {
        return at;
    }
    let shown = iced::Point::new(center.x, top - pill.y);
    cursor_on_plane(&screen_ray(camera, shown, bounds), frame).unwrap_or(at)
}

/// Where the values of the live `sizes` that have a ruler show, clear of the `covered` boxes
/// where a spot allows. While a finger draws, those without one stack on top of them.
#[must_use]
pub fn live_spots(
    sizes: &[LiveSize],
    covered: &[(Point2D, Point2D)],
    state: &ModelingViewportState,
    view: View<'_>,
) -> Vec<Point2D> {
    let (camera, _, bounds) = view;
    let rulers: Vec<&Ruler> = sizes.iter().filter_map(|s| s.ruler.as_ref()).collect();
    let pill_height = dimension_layout::pill_height_px(state.inbox.touch_density);
    let pill = centered(dimension_layout::DEFAULT_PILL_PX, pill_height);
    #[allow(clippy::cast_precision_loss, reason = "a shape has at most two sizes")]
    let stacked = if state.tools.touch_lift.is_some() {
        (sizes.len() - rulers.len()) as f32 * (pill.height + STACK_GAP_PX)
    } else {
        0.0
    };
    let room = ValueRoom::of(state, bounds);
    let world_per_px = f64::from(camera.world_per_pixel(bounds.height.max(1.0)));
    let tool = &state.tools.tool_state;
    let spots = match (rulers.as_slice(), tool.line_side) {
        ([ruler], Some(side)) => {
            let width = (state.inbox.size_field).unwrap_or(dimension_layout::DEFAULT_PILL_PX);
            vec![dimension_layout::chain_spot(
                ruler,
                world_per_px,
                (width, pill_height),
                covered,
                (&tool.closing, side),
            )]
        }
        _ => dimension_layout::ruler_spots(
            &rulers,
            world_per_px,
            pill_height,
            covered,
            tool.size_side,
        ),
    };
    rulers
        .into_iter()
        .zip(spots)
        .map(|(ruler, at)| shown_at(ruler, at, (pill, stacked), &room, view))
        .collect()
}

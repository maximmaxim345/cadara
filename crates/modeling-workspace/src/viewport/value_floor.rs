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

/// The view a sketch shows in: its camera, the sketch's frame and the view's bounds.
pub type View<'a> = (&'a Camera, &'a ResolvedFrame, Rectangle);

/// What values keep clear of, in window pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ValueRoom {
    /// The suggestion bar while it shows.
    pub bar: Option<Rectangle>,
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
        }
    }

    /// The top of a value in the box `pill`, on top of the suggestion bar where it would reach
    /// under it.
    #[must_use]
    pub fn top(&self, pill: Rectangle) -> f32 {
        self.bar.map_or(pill.y, |bar| {
            top_above(pill.position(), pill.width, pill.height, bar)
        })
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

/// Where the value of `ruler` placed at `at` shows, in the box `pill` around that spot.
///
/// An angle keeps its spot: that only gives its arc's radius, and the value sits on the arc.
#[must_use]
pub fn shown_at(
    ruler: &Ruler,
    at: Point2D,
    pill: Rectangle,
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
    let top = room.top(placed);
    if (top - placed.y).abs() < f32::EPSILON {
        return at;
    }
    let shown = iced::Point::new(center.x, top - pill.y);
    cursor_on_plane(&screen_ray(camera, shown, bounds), frame).unwrap_or(at)
}

/// Where the values of the live `sizes` that have a ruler show, clear of the `covered` boxes
/// where a spot allows.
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
    let room = ValueRoom::of(state, bounds);
    let spots = dimension_layout::ruler_spots(
        &rulers,
        f64::from(camera.world_per_pixel(bounds.height.max(1.0))),
        pill_height,
        covered,
        state.tools.tool_state.size_side,
    );
    rulers
        .into_iter()
        .zip(spots)
        .map(|(ruler, at)| shown_at(ruler, at, pill, &room, view))
        .collect()
}

//! Where a value box sits: beside the tip of its handle, inside the view.

use crate::view_frame::{clear_spot, is_clear};
use modeling_module::operation::sketch_pattern::PatternValue;
use modeling_workspace::viewport::pattern_handles;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::{HandleTarget, ValueHandle, KNOB_PX};

/// How far above a dragging finger the box sits.
const ABOVE_FINGER_PX: f32 = 76.0;
/// How far a pattern box keeps from the knobs of the pattern's handles.
const KNOB_CLEAR_PX: f32 = 4.0;
/// Gap between the handle's tip and the box.
const TIP_GAP_PX: f32 = 16.0;
/// How far the box sits along the handle past its tip.
const ALONG_PX: f32 = 14.0;

/// Half the size of a box `width` wide.
#[must_use]
pub fn half(width: f32) -> glam::Vec2 {
    glam::Vec2::new(width, icara::VALUE_BOX_HEIGHT) / 2.0
}

/// The range the center of a box `width` wide keeps to inside `area`, below `top_inset`.
#[must_use]
pub fn center_range(area: iced::Rectangle, top_inset: f32, width: f32) -> (glam::Vec2, glam::Vec2) {
    let half = half(width);
    let low = glam::Vec2::new(area.x, area.y + top_inset) + half;
    let high = (glam::Vec2::new(area.x + area.width, area.y + area.height) - half).max(low);
    (low, high)
}

/// The centers of a box `width` wide on either side of a handle whose tip at `tip` points
/// along `direction`, each moved into `low` to `high`.
#[must_use]
pub fn beside_tip(
    tip: glam::Vec2,
    direction: glam::Vec2,
    width: f32,
    (low, high): (glam::Vec2, glam::Vec2),
) -> [glam::Vec2; 2] {
    let half = half(width);
    let side = glam::Vec2::new(-direction.y, direction.x);
    let beside = side * (TIP_GAP_PX + side.abs().dot(half));
    [1.0, -1.0].map(|s| (tip + direction * ALONG_PX + beside * s).clamp(low, high))
}

/// A box or a panel in the window: its top left and its bottom right corner.
type Span = (glam::Vec2, glam::Vec2);

/// `content`, a box `width` wide, centered on `center` in the window.
///
/// A finger hits it within 44 px, unless it lands on one of the `panels` or nearer to a handle of
/// the view or to one of the `others`, the boxes of other values.
pub fn placed<'a, Message: 'a>(
    viewport: &viewport::Viewport,
    panels: Vec<Span>,
    others: Vec<Span>,
    center: glam::Vec2,
    width: f32,
    content: impl Into<iced::Element<'a, Message>>,
) -> iced::Element<'a, Message> {
    let half = half(width);
    let bounds = viewport.bounds();
    let state = viewport.state.plugin_state::<ModelingViewportState>();
    let nearer = move |at: iced::Point, distance: f32| {
        let away = |&(min, max): &Span| {
            let size = iced::Size::new(max.x - min.x, max.y - min.y);
            iced::Rectangle::new(iced::Point::new(min.x, min.y), size).distance(at)
        };
        panels.iter().any(|panel| away(panel) <= 0.0)
            || others.iter().any(|other| away(other) < distance)
            || state.as_ref().is_some_and(|state| {
                let at = at - iced::Vector::new(bounds.x, bounds.y);
                state.handle_within(at, local(bounds), distance)
            })
    };
    iced::widget::container(icara::hit_area_unless(icara::shield(content), nearer))
        .padding(iced::Padding {
            top: center.y - half.y,
            left: center.x - half.x,
            right: 0.0,
            bottom: 0.0,
        })
        .into()
}

/// What the box beside a handle shows: the handle, the value and whether a finger drags.
pub struct Shown {
    pub handle: ValueHandle,
    pub value: f64,
    pub finger: Option<iced::Point>,
}

/// The center of a box `width` wide beside the handle of `shown` or above the finger dragging it,
/// clear of `covers` where it can be. `view` is the view with its corner at the origin.
#[must_use]
pub fn beside_handle(
    state: &ModelingViewportState,
    view: iced::Rectangle,
    shown: &Shown,
    width: f32,
    covers: &[(glam::Vec2, glam::Vec2)],
) -> Option<glam::Vec2> {
    let camera = &state.view.camera;
    // Far away the arrow tip turns edge on, so the box sits beside the anchor to take the value typed back.
    let (tip, direction) = shown
        .handle
        .tip_on_screen(shown.value, camera, view)
        .or_else(|| shown.handle.tip_on_screen(0.0, camera, view))?;
    let (low, high) = center_range(view, state.inbox.top_inset, width);
    if let Some(finger) = shown.finger {
        return Some(glam::Vec2::new(finger.x, finger.y - ABOVE_FINGER_PX).clamp(low, high));
    }
    let spots = beside_tip(tip, direction, width, (low, high));
    Some(clear_spot(spots, half(width), covers, low, high))
}

/// The values of the open pattern dialog whose boxes show, each with the center of its box.
///
/// A box is as wide as `width` says. It takes the side of its handle clear of `panels`, the knobs and
/// the boxes before it, and hides while its handle's tip lies outside the view or under a panel or
/// no side is clear. The box of `typing` stays, at the edge of the view when its handle left it, and
/// where the handle was when an expression took it.
#[must_use]
pub fn beside_pattern_handles(
    state: &ModelingViewportState,
    view: iced::Rectangle,
    panels: &[(glam::Vec2, glam::Vec2)],
    typing: Option<PatternValue>,
    width: impl Fn(PatternValue) -> f32,
) -> Vec<(PatternValue, glam::Vec2)> {
    let reach = glam::Vec2::splat(KNOB_PX + KNOB_CLEAR_PX);
    let handles = pattern_handles::drawn(state);
    let missing = typing.and_then(|typing| undrawn(state, view, &handles, typing));
    let knobs = handles.iter().filter_map(|handle| {
        let at = state
            .view
            .camera
            .world_to_screen(handle.at(handle.value).to_array().map(f64::from), view)?;
        let at = glam::Vec2::new(at.x, at.y);
        Some((at - reach, at + reach))
    });
    let mut covers: Vec<_> = panels.iter().copied().chain(knobs).collect();
    let mut spots = Vec::new();
    // The typed box first, so no other takes its place.
    for handle in missing.iter().chain(&handles) {
        let HandleTarget::Pattern(value) = handle.target else {
            continue;
        };
        let typed = typing == Some(value);
        let tip = handle.tip_on_screen(handle.value, &state.view.camera, view);
        let in_view = tip.is_some_and(|(tip, _)| {
            view.contains(iced::Point::new(tip.x, tip.y)) && is_clear(tip, glam::Vec2::ZERO, panels)
        });
        if !in_view && !typed {
            continue;
        }
        let shown = Shown {
            handle: handle.clone(),
            value: handle.value,
            finger: state
                .tools
                .value_drag
                .as_ref()
                .filter(|d| d.handle.target == handle.target && d.touch)
                .map(|_| state.view.cursor_position),
        };
        let width = width(value);
        let half = half(width);
        let Some(center) = beside_handle(state, view, &shown, width, &covers)
            .filter(|center| typed || is_clear(*center, half, &covers))
        else {
            continue;
        };
        covers.push((center - half, center + half));
        spots.push((value, center));
    }
    spots
}

/// The handle the open pattern of placed parts would have for `typing`, `None` while it draws one.
fn undrawn(
    state: &ModelingViewportState,
    view: iced::Rectangle,
    drawn: &[ValueHandle],
    typing: PatternValue,
) -> Option<ValueHandle> {
    let target = HandleTarget::Pattern(typing);
    if drawn.iter().any(|handle| handle.target == target) {
        return None;
    }
    let (pattern, _) = state.inbox.part_pattern.as_ref()?;
    let handles = pattern_handles::part_pattern_handles(pattern, &state.view.camera, view.height);
    handles.into_iter().find(|handle| handle.target == target)
}

/// `bounds` moved to the origin, as the view's camera projects onto it.
#[must_use]
pub const fn local(bounds: iced::Rectangle) -> iced::Rectangle {
    iced::Rectangle {
        x: 0.0,
        y: 0.0,
        ..bounds
    }
}

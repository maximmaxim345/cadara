//! Where a value box sits: beside the tip of its handle, inside the view.

/// Gap between the handle's tip and the box.
const TIP_GAP_PX: f32 = 16.0;
/// How far the box sits along the handle past its tip.
const ALONG_PX: f32 = 14.0;

/// How far above a dragging finger a value or a tip sits.
pub const ABOVE_FINGER_PX: f32 = 76.0;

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

/// `content`, a box `width` wide, centered on `center` in the window.
pub fn placed<'a, Message: 'a>(
    center: glam::Vec2,
    width: f32,
    content: impl Into<iced::Element<'a, Message>>,
) -> iced::Element<'a, Message> {
    let half = half(width);
    iced::widget::container(icara::shield(content))
        .padding(iced::Padding {
            top: center.y - half.y,
            left: center.x - half.x,
            right: 0.0,
            bottom: 0.0,
        })
        .into()
}

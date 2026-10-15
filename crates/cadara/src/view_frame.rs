//! Where the scene fits between the floating panels, and where the view cube sits, for every workspace.

use modeling_workspace::viewport::navigation::view_cube::{VIEW_CUBE_MARGIN, VIEW_CUBE_SIZE};
use modeling_workspace::viewport::state::ModelingViewportState;

/// Gap between the floating panels and the window edge.
pub const MARGIN: f32 = 10.0;

/// Viewport margins under the floating header, the left column, and the view cube.
pub const COLUMN_INSETS: iced::Padding = iced::Padding {
    top: crate::PANEL_TOP,
    left: crate::COLUMN_MARGIN + crate::SIDE_PANEL_WIDTH + MARGIN,
    right: VIEW_CUBE_MARGIN + VIEW_CUBE_SIZE + MARGIN,
    bottom: 0.0,
};

/// Tells the viewport which part of it lies inside `insets`, and where the view cube goes.
pub fn sync_free_frame(viewport: &viewport::Viewport, insets: iced::Padding) {
    let bounds = viewport.bounds();
    let (free_width, free_height) = (
        bounds.width - insets.left - insets.right,
        bounds.height - insets.top - insets.bottom,
    );
    let frame = (free_width > 0.0 && free_height > 0.0).then(|| iced::Rectangle {
        x: insets.left / bounds.width,
        y: insets.top / bounds.height,
        width: free_width / bounds.width,
        height: free_height / bounds.height,
    });
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            s.free_frame = frame;
            s.top_inset = crate::PANEL_TOP;
        });
}

/// The camera turns to a view, which needs a frame after every drawn one while its tab shows.
pub fn animating(viewport: &viewport::Viewport) -> bool {
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.view_animation.is_some())
        .unwrap_or_default()
}

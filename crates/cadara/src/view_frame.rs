//! Where the scene fits between the floating panels and where the view cube
//! sits, the camera saved for the user, and the drag value label, for every workspace.

use modeling_module::expression::{AngleUnit, Units};
use modeling_module::number::Unit;
use modeling_module::persistent_user_data::SavedView;
use modeling_workspace::viewport::manipulator::Handle;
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

/// The camera turns to a view or a press is held for the pick list, which
/// needs a frame after every drawn one while its tab shows.
pub fn animating(viewport: &viewport::Viewport) -> bool {
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            s.view_animation.is_some() || s.hold.is_some()
        })
        .unwrap_or_default()
}

/// Viewport margins while a dialog of `dialog_height` is open beside the
/// left column: the part beside it or the part below it, whichever is larger.
pub fn dialog_insets(viewport: &viewport::Viewport, dialog_height: f32) -> iced::Padding {
    let beside = iced::Padding {
        left: crate::DIALOG_LEFT + crate::DIALOG_WIDTH + MARGIN,
        ..COLUMN_INSETS
    };
    let below = iced::Padding {
        top: crate::PANEL_TOP + dialog_height + MARGIN,
        ..COLUMN_INSETS
    };
    let bounds = viewport.bounds();
    let area = |p: iced::Padding| {
        (bounds.width - p.left - p.right).max(0.0) * (bounds.height - p.top - p.bottom).max(0.0)
    };
    if area(below) > area(beside) {
        below
    } else {
        beside
    }
}

/// The column of an open dialog, in fractions of the view's size.
pub fn dialog_cover(viewport: &viewport::Viewport) -> iced::Rectangle {
    let bounds = viewport.bounds();
    iced::Rectangle {
        x: crate::DIALOG_LEFT / bounds.width,
        y: crate::PANEL_TOP / bounds.height,
        width: crate::DIALOG_WIDTH / bounds.width,
        height: 1.0 - crate::PANEL_TOP / bounds.height,
    }
}

/// Saves the camera of the data on screen for this user when it moved
/// since it opened, `stored` reading the saved view and `change` setting it.
pub fn save_view<M: module::Module, S>(
    cx: &mut workspace::Context<'_, S>,
    stored: impl FnOnce(&M::PersistentUserData) -> Option<SavedView>,
    change: impl FnOnce(SavedView) -> <M::PersistentUserData as module::DataSection>::Args,
) {
    let Some((view, default)) = cx
        .viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| (s.saved_view(), s.default_view()))
    else {
        return;
    };
    let Some(data) = cx.view.open_data_by_id::<M>(cx.data) else {
        return;
    };
    if stored(data.persistent_user)
        .unwrap_or(default)
        .same_as(&view)
    {
        return;
    }
    let mut cb = project::ChangeBuilder::from(&data);
    data.apply_persistent_user(change(view), &mut cb);
    cx.commit_user_state(cb);
}

/// The value of the manipulator or value handle drag next to the cursor, in `units`.
pub fn drag_label<'a, M: 'a>(
    viewport: &viewport::Viewport,
    units: Units,
) -> Option<iced::Element<'a, M>> {
    let state = viewport.state.plugin_state::<ModelingViewportState>()?;
    // The manipulator shows how far it moved, a value handle the value itself.
    let (unit, value, signed) = if let Some(drag) = &state.manipulator_drag {
        let unit = match drag.handle {
            Handle::Ring(_) => Unit::Degree,
            Handle::Arrow(_) | Handle::Center => Unit::Millimeter,
        };
        (unit, drag.value, true)
    } else {
        let drag = state.value_drag.as_ref()?;
        (drag.handle.number.unit(), drag.value, false)
    };
    let sign = if signed && value > 0.0 { "+" } else { "" };
    let value = crate::ui::numbers::value_text(units, unit, value);
    let label = match (unit, units.angle) {
        (Unit::Degree, AngleUnit::Degree) => format!("{sign}{value}\u{b0}"),
        (Unit::Degree, AngleUnit::Radian) => format!("{sign}{value} rad"),
        _ => format!("{sign}{value} {}", units.length.suffix()),
    };
    let bounds = viewport.bounds();
    let at = state.cursor_position;
    Some(
        iced::widget::container(icara::tip(label))
            .padding(iced::Padding {
                top: bounds.y + at.y + 18.0,
                left: bounds.x + at.x + 14.0,
                right: 0.0,
                bottom: 0.0,
            })
            .into(),
    )
}

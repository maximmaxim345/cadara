//! Where the scene fits between the floating panels and where the view cube
//! sits, the camera saved for the user, and the drag value label, for every workspace.

use modeling_module::expression::{AngleUnit, Units};
use modeling_module::number::Unit;
use modeling_module::persistent_user_data::SavedView;
use modeling_workspace::viewport::manipulator::Handle;
use modeling_workspace::viewport::navigation::view_cube::{VIEW_CUBE_MARGIN, VIEW_CUBE_SIZE};
use modeling_workspace::viewport::state::{FitIfCovered, ModelingViewportState};

/// Gap between the floating panels and the window edge.
pub const MARGIN: f32 = 10.0;

/// Viewport margins under the floating header, the left column, and the view cube.
pub const COLUMN_INSETS: iced::Padding = iced::Padding {
    top: crate::PANEL_TOP,
    left: crate::COLUMN_MARGIN + crate::SIDE_PANEL_WIDTH + MARGIN,
    right: VIEW_CUBE_MARGIN + VIEW_CUBE_SIZE + MARGIN,
    bottom: 0.0,
};

/// Tells the viewport which part of it lies inside `insets`, if known, and where the view cube goes.
pub fn sync_free_frame(viewport: &viewport::Viewport, insets: Option<iced::Padding>) {
    let bounds = viewport.bounds();
    let frame = insets.and_then(|insets| {
        let (free_width, free_height) = (
            bounds.width - insets.left - insets.right,
            bounds.height - insets.top - insets.bottom,
        );
        (free_width > 0.0 && free_height > 0.0).then(|| iced::Rectangle {
            x: insets.left / bounds.width,
            y: insets.top / bounds.height,
            width: free_width / bounds.width,
            height: free_height / bounds.height,
        })
    });
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            s.free_frame = frame;
            s.top_inset = crate::PANEL_TOP;
        });
}

/// The camera turns to a view, a press waits for its long press, the dot
/// of an ended orbit waits to fade or a dragged point's snap settles, which
/// needs a frame after every drawn one while its tab shows.
pub fn animating(viewport: &viewport::Viewport) -> bool {
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            s.view_animation.is_some()
                || s.recognizer.waiting()
                || s.point_drag.as_ref().is_some_and(|d| d.settling)
                || (s.pivot_dot.is_some() && !s.pivot.is_some_and(|p| p.held))
        })
        .unwrap_or_default()
}

/// Viewport margins while a dialog of `dialog_height` is open beside the
/// left column: the part beside it or the part below it, whichever is larger.
/// `None` while the dialog waits for its height.
pub fn dialog_insets(viewport: &viewport::Viewport, dialog_height: f32) -> Option<iced::Padding> {
    if dialog_height <= 0.0 {
        return None;
    }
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
    Some(if area(below) > area(beside) {
        below
    } else {
        beside
    })
}

/// The floating panels over the view while a dialog of `dialog_height` is
/// open, in fractions of the view's size: the header, the left column, the
/// dialog, and the view cube with the buttons under it.
pub fn covers(viewport: &viewport::Viewport, dialog_height: f32) -> Vec<iced::Rectangle> {
    /// Height of the view buttons under the view cube, with their gap.
    const VIEW_CONTROLS: f32 = 40.0;
    let bounds = viewport.bounds();
    let fraction = |x: f32, y: f32, width: f32, height: f32| iced::Rectangle {
        x: x / bounds.width,
        y: y / bounds.height,
        width: width / bounds.width,
        height: height / bounds.height,
    };
    // Panels not measured yet count as large as they can get.
    let (header, column) = viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| (s.header_height, s.column_height))
        .unwrap_or_default();
    let header = if header > 0.0 {
        header
    } else {
        crate::PANEL_TOP
    };
    let column = if column > 0.0 {
        column
    } else {
        bounds.height - crate::PANEL_TOP
    };
    vec![
        fraction(0.0, 0.0, bounds.width, header),
        fraction(
            crate::COLUMN_MARGIN,
            crate::PANEL_TOP,
            crate::SIDE_PANEL_WIDTH,
            column,
        ),
        fraction(
            crate::DIALOG_LEFT,
            crate::PANEL_TOP,
            crate::DIALOG_WIDTH,
            dialog_height,
        ),
        fraction(
            bounds.width - VIEW_CUBE_MARGIN - VIEW_CUBE_SIZE,
            crate::PANEL_TOP,
            VIEW_CUBE_SIZE,
            VIEW_CUBE_SIZE + VIEW_CONTROLS,
        ),
    ]
}

/// Viewport margin the suggestion bar keeps free at the bottom.
pub const SUGGESTION_BAR_SPACE: f32 = 2.0f32.mul_add(
    crate::document_page::SUGGESTION_BAR_GAP,
    icara::suggestion_bar::HEIGHT,
);

/// The suggestion bar at the bottom center, in fractions of the view's size.
pub fn suggestion_bar_cover(viewport: &viewport::Viewport) -> iced::Rectangle {
    use icara::suggestion_bar::{HEIGHT, WIDTH};
    let bounds = viewport.bounds();
    iced::Rectangle {
        x: (bounds.width - WIDTH) / 2.0 / bounds.width,
        y: (bounds.height - crate::document_page::SUGGESTION_BAR_GAP - HEIGHT) / bounds.height,
        width: WIDTH / bounds.width,
        height: HEIGHT / bounds.height,
    }
}

/// Asks the viewport to frame the scene once `draft` builds, if it reaches under the panels.
pub fn request_fit(viewport: &viewport::Viewport, draft: Option<uuid::Uuid>, dialog_height: f32) {
    let fit = FitIfCovered {
        draft,
        covers: covers(viewport, dialog_height),
        zoom_out: false,
    };
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.fit_if_covered = Some(fit));
}

/// The dialog on screen, framing the scene beside it once its height is known.
#[derive(Debug, Default)]
pub struct DialogFrame<K> {
    shown: K,
    pending: bool,
}

impl<K: PartialEq> DialogFrame<K> {
    /// Notes the dialog `key` on screen, measuring a newly shown one again and framing beside it when `frames`.
    pub fn show(&mut self, key: K, frames: bool, dialog_height: &mut f32) {
        if key != self.shown {
            self.shown = key;
            self.pending = frames;
            *dialog_height = 0.0;
        }
    }

    /// Asks the viewport to frame the scene beside a newly shown dialog once it has its height.
    pub fn request(
        &mut self,
        viewport: &viewport::Viewport,
        draft: Option<uuid::Uuid>,
        dialog_height: f32,
    ) {
        if dialog_height > 0.0 && std::mem::take(&mut self.pending) {
            request_fit(viewport, draft, dialog_height);
        }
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

/// How far the manipulator moved during its drag, next to the cursor, in `units`.
pub fn drag_label<'a, M: 'a>(
    viewport: &viewport::Viewport,
    units: Units,
) -> Option<iced::Element<'a, M>> {
    let state = viewport.state.plugin_state::<ModelingViewportState>()?;
    let drag = state.manipulator_drag.as_ref()?;
    let unit = match drag.handle {
        Handle::Ring(_) => Unit::Degree,
        Handle::Arrow(_) | Handle::Center => Unit::Millimeter,
    };
    let value = drag.value;
    let sign = if value > 0.0 { "+" } else { "" };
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
